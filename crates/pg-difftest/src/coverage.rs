//! `coverage`: which of gram.y's rules `Parser::parse` reduces, which
//! error sites of the parser's C it hits with PostgreSQL's message, which
//! keywords it sees in each position of their category, and which
//! contexts of rules it reaches, against the checked-in record of those
//! it did not before (decisions D50, D65-D67 and D90).
//!
//! ```text
//! cargo run --release -p pg-difftest --features coverage -- coverage \
//!     [--write] [--jobs N] [--golden] [--inputs] [--keywords] [--corpus]
//!     [--corpus-file FILE]
//!     [--sentences rules|actions|depth|mutations|splices|errors|contexts|walks|
//!                  accepted|spellings|operands|chains|all]
//!     [SCRIPT...]
//! ```
//!
//! With `pg-parser`'s `coverage` feature, the action dispatcher counts
//! the reductions of every rule ([`pg_parser::coverage`]). The dispatcher
//! runs one action arm per reduction, the default `$$ = $1` included, so
//! a rule reduced is an action arm run. The command parses input sets
//! ([`inputs`]; only `check` runs `--depth`) with `Parser::parse` in this
//! process, on `--jobs` threads, and reads the counters after each set.
//! It prints, for each set, the rules it reduces and those only it
//! reduces, then the rules no set reduces. A panic in our parser fails
//! the run (AGENT.md rule 6).
//!
//! Every error and notice names the call of PostgreSQL's C that raises
//! it ([`pg_lexer::site`]). When a parse raises anything, the oracle
//! parses the input too, on the pool, and a site counts as hit when the
//! message equals PostgreSQL's, site included ([`sites`]). A message
//! equal to PostgreSQL's that names another site fails the run (the
//! port names the wrong call); one that differs is `check`'s to fail
//! on, and hits nothing. The `coverage` feature therefore includes
//! `oracle`.
//!
//! Without flags it parses its default inputs, the golden inputs,
//! `inputs/recognizer.txt` and `inputs/modes.txt`, every keyword in every
//! position of its category, the regression corpus and the statements
//! derived from the automaton for every rule and for the contexts of
//! rules ([`DEFAULT_SETS`]), and compares the rules reduced, the sites
//! hit, the keyword pairs seen and the contexts reached with
//! `baselines/<major>-coverage.txt` (`pg18-coverage.txt`,
//! `pg19-coverage.txt`). That file lists the rules of gram.y that the
//! default inputs do not reduce, one `not_reduced` line each, in gram.y's
//! order, by signature (`Grammar::rule_signature`; rule numbers change
//! between PostgreSQL versions, signatures rarely), and the sites they do
//! not hit, one `site_not_hit` line each, in the table's order, by file
//! and line, with the site's context and message. The run fails when any
//! other rule of gram.y is not reduced or any other site is not hit, so
//! every rule and site a run once covered stays covered, and those a new
//! pin adds have to be covered or listed. A listed rule or site that is
//! covered now is reported, and `--write` drops it. `--write` rewrites the
//! file from the default inputs; the commit has to say why a rule or a
//! site joins the list. With flags, nothing is compared.
//!
//! The third counter is for keywords in each category position
//! ([`pg_parser::coverage::keyword_pairs`]): a pair is a rule that
//! reduces a keyword to its category (`unreserved_keyword: ABORT_P`) and
//! a rule that then uses the category (`ColId: unreserved_keyword`). A
//! rule reduced says only that its keyword was seen somewhere; a pair
//! says it was seen where the category stands in that rule. The record
//! lists the pairs not seen, one `pair_not_seen` line each, by the rule
//! that uses the category, in gram.y's order, then by keyword, and the
//! run fails when any other pair is not seen.
//!
//! The last three are the contexts of rules ([`contexts`], TODO.md item
//! 29): the items of the states that each reduction pops, the goto edge
//! it takes, and the rule that built each nonterminal of the right-hand
//! side. An analysis of the tables says which of them some input can
//! reach, and the run fails if an input reaches one that it calls
//! unreachable: the analysis is wrong. The record gives each kind's
//! count of targets, of those `Parser::parse` can reach and of those
//! reached (`items`, `items_reachable`, `items_reached`, and the same for
//! `gotos` and `triples`), then the targets that `Parser::parse` can
//! reach and the inputs did not, one `item_not_reached`,
//! `goto_not_reached` or `triple_not_reached` line each, by the kernel of
//! the state and the signatures of the rules. The run fails when any
//! other target is not reached, as for rules.
//!
//! The last counter is for the fields of the trees ([`fields`], TODO.md
//! item 26, decision D106): which fields of each node type hold a value
//! other than their default in some tree that a default input's parse
//! builds, and which values each enum field holds. Its list,
//! `baselines/<major>-field-coverage.txt`, gives each gap a reason, and is
//! exact both ways: the run fails on a gap that the list does not have and
//! on a listed gap that an input fills. `--write` rewrites it and keeps
//! the reasons of the lines that stay; the run fails on a reason left
//! `unexplained` too (decision D129).

use std::collections::{BTreeSet, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use pg_grammar_tables::Active;
use pg_grammar_tables::Grammar;
use pg_lexer::Site;
use pg_parser::Parser;

use crate::check::inputs::{self, Input, Selection};
use crate::check::ours::catching;
use crate::paths;
use crate::pool::{Oracle, Pool, Unanswered};
use crate::sentences::{KINDS, Set};

mod contexts;
mod fields;
mod sites;

/// The checked-in record of the build's major, relative to the workspace
/// root (decision D69).
#[cfg(feature = "pg18")]
const PATH: &str = "crates/pg-difftest/baselines/pg18-coverage.txt";
#[cfg(all(feature = "pg19", not(feature = "pg18")))]
const PATH: &str = "crates/pg-difftest/baselines/pg19-coverage.txt";

/// The input sets of a run without flags, whose rules [`PATH`] records.
pub const DEFAULT_SETS: &str =
    "golden, inputs, keywords, corpus, sentences-rules, sentences-contexts";

/// How many panics, rules not reduced, sites not hit, keyword pairs not
/// seen, contexts not reached and differences the run prints.
const SHOWN: usize = 20;

/// What follows a kind's name ([`KINDS`]) in the record's count lines.
const COUNTS: [&str; 3] = ["", "_reachable", "_reached"];

pub fn run(args: &[String]) -> crate::CmdResult {
    if !cfg!(feature = "coverage") {
        return Err(
            "coverage needs pg-parser's counters and the oracle: cargo run --release -p \
             pg-difftest --features coverage -- coverage"
                .into(),
        );
    }
    let mut selection = Selection::default();
    let mut write = false;
    let mut jobs = Pool::default_jobs();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if selection.take(arg, &mut args)? {
            continue;
        }
        match arg.as_str() {
            "--write" => write = true,
            "--jobs" => {
                jobs = args
                    .next()
                    .and_then(|n| n.parse().ok())
                    .ok_or("--jobs needs a number")?;
            }
            other if other.starts_with("--") => {
                return Err(format!("coverage: unknown argument {other:?}"));
            }
            script => selection.scripts.push(PathBuf::from(script)),
        }
    }
    let default = selection.is_empty();
    if write && !default {
        return Err(format!(
            "coverage --write records the default inputs ({DEFAULT_SETS}); name no input set"
        ));
    }
    if default {
        selection = Selection {
            golden: true,
            inputs: true,
            keywords: true,
            corpus: true,
            sentences: vec![Set::Rules, Set::Contexts],
            ..Selection::default()
        };
    }
    let started = Instant::now();
    let read = inputs::read(&selection, None)?;
    // Making the contexts sentences parsed statements that are not inputs.
    pg_parser::coverage::reset();
    let pool = Pool::new(jobs)?;
    let recorder = fields::Recorder::new();
    let mut sets = Vec::new();
    let mut panics = Vec::new();
    let mut hit = BTreeSet::new();
    let mut wrong = Vec::new();
    let mut differs = Vec::new();
    // The inputs that the oracle had no answer for, and the first few.
    let mut unanswered = Unanswered::default();
    let mut not_comparable = Vec::new();
    let mut before = counts();
    for run in read.list.chunk_by(|a, b| a.set == b.set) {
        let set = run[0].set;
        let parse_started = Instant::now();
        // The oracle parses only the inputs whose parse raised something.
        let results = pool.map(run, |oracle, input| parse(oracle, input, &recorder));
        let after = counts();
        for (input, result) in run.iter().zip(results) {
            match result {
                Ok(seen) => {
                    hit.extend(seen.hit);
                    wrong.extend(seen.wrong);
                    differs.extend(seen.differs);
                    if let Some(crash) = seen.crash {
                        unanswered.crash(&crash);
                        if not_comparable.len() < SHOWN {
                            not_comparable.push(format!(
                                "NOT COMPARABLE {} {}: {crash}",
                                input.set, input.label
                            ));
                        }
                    }
                }
                Err(message) => {
                    panics.push(format!("PANIC {} {}: {message}", input.set, input.label));
                }
            }
        }
        sets.push(SetRules {
            set,
            statements: run.len(),
            reduced: after.iter().zip(&before).map(|(a, b)| a > b).collect(),
            read: read
                .read
                .iter()
                .find(|(s, _)| *s == set)
                .map(|&(_, time)| time)
                .unwrap_or_default(),
            parse: parse_started.elapsed(),
        });
        before = after;
    }
    let rules = Rules::of_grammar();
    let reduced: Vec<bool> = (0..rules.signatures.len())
        .map(|i| sets.iter().any(|s| s.reduced[i]))
        .collect();
    let mut out = String::new();
    for panic in panics.iter().take(SHOWN) {
        let _ = writeln!(out, "{panic}");
    }
    for line in &not_comparable {
        let _ = writeln!(out, "{line}");
    }
    if unanswered.count() > SHOWN {
        let _ = writeln!(
            out,
            "... and {} more not comparable",
            unanswered.count() - SHOWN
        );
    }
    table(&mut out, &sets, &reduced);
    let not_reduced: Vec<usize> = (0..reduced.len()).filter(|&i| !reduced[i]).collect();
    for &i in not_reduced.iter().take(SHOWN) {
        let _ = writeln!(out, "NOT REDUCED {}", rules.describe(i));
    }
    if not_reduced.len() > SHOWN {
        let _ = writeln!(
            out,
            "... and {} more not reduced ({PATH} lists them all)",
            not_reduced.len() - SHOWN
        );
    }
    let not_hit: Vec<Site> = Site::all().filter(|site| !hit.contains(site)).collect();
    for &site in not_hit.iter().take(SHOWN) {
        let _ = writeln!(
            out,
            "NOT HIT {} {}",
            sites::key(site),
            sites::describe(site)
        );
    }
    if not_hit.len() > SHOWN {
        let _ = writeln!(
            out,
            "... and {} more not hit ({PATH} lists them all)",
            not_hit.len() - SHOWN
        );
    }
    let pairs = pg_parser::coverage::keyword_pairs();
    let seen: HashSet<(u16, u16)> = pg_parser::coverage::pairs_snapshot()
        .into_iter()
        .map(|(pair, _)| pair)
        .collect();
    let pairs_seen: Vec<bool> = pairs.iter().map(|pair| seen.contains(pair)).collect();
    let not_seen: Vec<(u16, u16)> = pairs
        .iter()
        .zip(&pairs_seen)
        .filter(|&(_, &seen)| !seen)
        .map(|(&pair, _)| pair)
        .collect();
    for &pair in not_seen.iter().take(SHOWN) {
        let _ = writeln!(out, "NOT SEEN {}", describe_pair(pair));
    }
    if not_seen.len() > SHOWN {
        let _ = writeln!(
            out,
            "... and {} more not seen ({PATH} lists them all)",
            not_seen.len() - SHOWN
        );
    }
    for line in wrong.iter().chain(&differs).take(SHOWN) {
        let _ = writeln!(out, "{line}");
    }
    let analysis_started = Instant::now();
    let contexts = contexts::report()?;
    contexts::table(&mut out, &contexts);
    let gaps = || contexts.gaps.iter().flatten();
    for (_, describe) in gaps().take(SHOWN) {
        let _ = writeln!(out, "NOT REACHED {describe}");
    }
    if gaps().count() > SHOWN {
        let _ = writeln!(
            out,
            "... and {} more not reached ({PATH} lists them all)",
            gaps().count() - SHOWN
        );
    }
    for line in contexts.unsound.iter().take(SHOWN) {
        let _ = writeln!(out, "UNSOUND {line}");
    }
    let field_report = recorder.report();
    print!("{out}");
    let sites_hit: Vec<bool> = Site::all().map(|site| hit.contains(&site)).collect();
    println!(
        "coverage: {} statements in {:.1?}; {} of {} rules reduced; {} of {} error sites hit \
         with PostgreSQL's message and site; {} of {} keyword pairs seen; {} message(s) from \
         the wrong site, {} different from PostgreSQL's (`check` reports them); {} panicked",
        read.list.len(),
        started.elapsed(),
        reduced.iter().filter(|&&r| r).count(),
        reduced.len(),
        sites_hit.iter().filter(|&&h| h).count(),
        sites_hit.len(),
        pairs.len() - not_seen.len(),
        pairs.len(),
        wrong.len(),
        differs.len(),
        panics.len()
    );
    // The oracle parses each input whose parse raised an error or a
    // notice, to compare the site; no input of the sets crashes it.
    println!(
        "coverage: of the inputs whose parse raised something, {}",
        unanswered.line()
    );
    let [items, gotos, triples] = contexts.counts;
    println!(
        "coverage: of the contexts Parser::parse can reach, {} of {} items, {} of {} gotos and \
         {} of {} triples reached; {} reached that the analysis calls unreachable; analysis \
         in {:.1?}",
        items[3],
        items[2],
        gotos[3],
        gotos[2],
        triples[3],
        triples[2],
        contexts.unsound.len(),
        analysis_started.elapsed()
    );
    println!(
        "coverage: {} of {} fields of node types hold a value other than their default, {} of \
         {} values of enum fields held; {} gaps",
        field_report.set,
        field_report.fields,
        field_report.held,
        field_report.values,
        field_report.gaps.len()
    );
    let mut problems = Vec::new();
    if let Err(problem) = crate::pool::any_input(read.list.len(), "inputs") {
        problems.push(problem);
    }
    if !panics.is_empty() {
        problems.push(format!("our parser panicked on {}", panics.len()));
    }
    if unanswered.count() > 0 {
        problems.push(format!(
            "the oracle had no answer for {} input(s), whose sites went uncompared",
            unanswered.count()
        ));
    }
    if !wrong.is_empty() {
        problems.push(format!(
            "{} message(s) equal to PostgreSQL's name another site than PostgreSQL's",
            wrong.len()
        ));
    }
    if !contexts.unsound.is_empty() {
        problems.push(format!(
            "the inputs reached {} context(s) that the analysis of the tables calls \
             unreachable (decision D90): the analysis is wrong",
            contexts.unsound.len()
        ));
    }
    let path = paths::workspace_root()?.join(PATH);
    let fields_path = paths::workspace_root()?.join(fields::PATH);
    if write {
        let (_, tag, commit) = paths::pin()?;
        let text = record(
            &tag,
            &commit,
            &rules,
            &Covered {
                reduced: &reduced,
                hit: &sites_hit,
                pairs: &pairs,
                seen: &pairs_seen,
                contexts: &contexts,
            },
        );
        paths::write_file(&path, text.as_bytes())?;
        println!("wrote {PATH}");
        // The reasons are written by hand: keep each one whose gap stays.
        let old = match std::fs::read_to_string(&fields_path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("{}: {e}", fields_path.display())),
        };
        let old = fields::read(&old).map_err(|e| format!("{}:{e}", fields::PATH))?;
        let text = fields::write(&tag, &commit, &field_report, &old);
        paths::write_file(&fields_path, text.as_bytes())?;
        let unexplained = fields::read(&text)
            .map_err(|e| format!("{}:{e}", fields::PATH))?
            .iter()
            .filter(|l| l.reason == fields::UNEXPLAINED)
            .count();
        if unexplained == 0 {
            println!("wrote {}", fields::PATH);
        } else {
            println!(
                "wrote {}: {unexplained} gap(s) need an input that fills each or the reason \
                 that none can, in place of `{}` (decision D129)",
                fields::PATH,
                fields::UNEXPLAINED
            );
        }
    } else if default {
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let listed = read_record(&text).map_err(|e| format!("{PATH}:{e}"))?;
        let change = compare(&listed, &rules, &reduced);
        print!("{}", change.text);
        if change.lost > 0 {
            problems.push(format!(
                "{} rule(s) not reduced that {PATH} does not list; if that is intended, run \
                 `coverage --write` and say why in the commit",
                change.lost
            ));
        }
        let change = compare_sites(&listed.site_not_hit, &sites_hit);
        print!("{}", change.text);
        if change.lost > 0 {
            problems.push(format!(
                "{} error site(s) not hit that {PATH} does not list; if that is intended, run \
                 `coverage --write` and say why in the commit",
                change.lost
            ));
        }
        let change = compare_pairs(&listed.pair_not_seen, &pairs, &pairs_seen);
        print!("{}", change.text);
        if change.lost > 0 {
            problems.push(format!(
                "{} keyword pair(s) not seen that {PATH} does not list; if that is intended, \
                 run `coverage --write` and say why in the commit",
                change.lost
            ));
        }
        for (k, listed) in listed.not_reached.iter().enumerate() {
            let change = compare_contexts(listed, &contexts, k);
            print!("{}", change.text);
            if change.lost > 0 {
                problems.push(format!(
                    "{} {}(s) not reached that {PATH} does not list; give an input that \
                     reaches each or, if none can, the reason in decision D90, then run \
                     `coverage --write`",
                    change.lost,
                    contexts::KINDS_ONE[k]
                ));
            }
        }
        let text = std::fs::read_to_string(&fields_path)
            .map_err(|e| format!("{}: {e}", fields_path.display()))?;
        let listed = fields::read(&text).map_err(|e| format!("{}:{e}", fields::PATH))?;
        let change = fields::compare(&listed, &field_report);
        print!("{}", change.text);
        if change.new + change.filled > 0 {
            problems.push(format!(
                "{} gap(s) of fields and enum values that {} does not list, and {} listed \
                 that an input filled or that are gone (decision D106: the list is exact); \
                 run `coverage --write`, then give each new gap a reason",
                change.new,
                fields::PATH,
                change.filled
            ));
        }
        if change.unexplained > 0 {
            problems.push(format!(
                "{} gap(s) of {} whose reason is `{}`: give each an input that fills it \
                 (inputs/recognizer.txt) or the reason that none can (decision D129)",
                change.unexplained,
                fields::PATH,
                fields::UNEXPLAINED
            ));
        }
    } else {
        println!("coverage: some input sets only; not compared with {PATH}");
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

/// `Parser::parse` on one input, in a fresh parser, catching a panic,
/// and what its error and notices hit ([`sites::compare`]). The verdict
/// does not matter to the rules: a statement that fails after a
/// reduction has still reduced the rule. The fields of the tree of a
/// parse that succeeds go to `recorder`.
fn parse(
    oracle: &mut Oracle,
    input: &Input,
    recorder: &fields::Recorder,
) -> Result<sites::Seen, String> {
    let ours = catching(|| Parser::new().parse(&input.sql, &input.parse_options()))?;
    if let Ok(out) = &ours {
        recorder.record(&out.ast, out.stmts);
    }
    Ok(match &ours {
        Ok(out) => sites::compare(oracle, input, None, &out.notices),
        Err(failure) => sites::compare(oracle, input, Some(&failure.error), &failure.notices),
    })
}

/// The reductions so far of gram.y's rules, `2..=YYNRULES`, in rule order
/// (rule 1, Bison's `$accept`, is never reduced).
fn counts() -> Vec<u32> {
    let mut counts = vec![0; usize::from(Active::YYNRULES) - 1];
    for (rule, n) in pg_parser::coverage::snapshot() {
        if let Some(count) = usize::from(rule)
            .checked_sub(2)
            .and_then(|i| counts.get_mut(i))
        {
            *count = n;
        }
    }
    counts
}

/// gram.y's rules, `2..=YYNRULES`, in rule order.
struct Rules {
    signatures: Vec<&'static str>,
    lines: Vec<u32>,
}

impl Rules {
    fn of_grammar() -> Rules {
        let rules = 2..=Active::YYNRULES;
        Rules {
            signatures: rules.clone().map(Active::rule_signature).collect(),
            lines: rules.map(Active::rule_line).collect(),
        }
    }

    fn describe(&self, i: usize) -> String {
        format!("gram.y L{}: {}", self.lines[i], self.signatures[i])
    }
}

/// What one input set reduced.
struct SetRules {
    set: &'static str,
    statements: usize,
    /// By rule, as in [`Rules`].
    reduced: Vec<bool>,
    read: Duration,
    parse: Duration,
}

/// The table of input sets: the rules each reduces, and those no other
/// set reduces.
fn table(out: &mut String, sets: &[SetRules], reduced: &[bool]) {
    let _ = writeln!(
        out,
        "{:<19} {:>10} {:>8} {:>9}  read s  parse s",
        "set", "statements", "reduced", "only here"
    );
    for (k, set) in sets.iter().enumerate() {
        let only = (0..reduced.len())
            .filter(|&i| {
                set.reduced[i]
                    && sets
                        .iter()
                        .enumerate()
                        .all(|(j, other)| j == k || !other.reduced[i])
            })
            .count();
        let _ = writeln!(
            out,
            "{:<19} {:>10} {:>8} {only:>9} {:>7.2} {:>8.2}",
            set.set,
            set.statements,
            set.reduced.iter().filter(|&&r| r).count(),
            set.read.as_secs_f64(),
            set.parse.as_secs_f64()
        );
    }
    let _ = writeln!(
        out,
        "{:<19} {:>10} {:>8} {:>9} {:>7.2} {:>8.2}",
        "all",
        sets.iter().map(|s| s.statements).sum::<usize>(),
        reduced.iter().filter(|&&r| r).count(),
        "",
        sets.iter().map(|s| s.read).sum::<Duration>().as_secs_f64(),
        sets.iter().map(|s| s.parse).sum::<Duration>().as_secs_f64()
    );
    let _ = writeln!(
        out,
        "of {} rules of gram.y; only here: reduced by no other set",
        reduced.len()
    );
}

/// What a run covered, as [`PATH`] records it.
struct Covered<'a> {
    /// By rule, as in [`Rules`].
    reduced: &'a [bool],
    /// By site, in the order of [`pg_lexer::site::SITES`].
    hit: &'a [bool],
    pairs: &'a [(u16, u16)],
    /// By pair, in the order of `pairs`.
    seen: &'a [bool],
    contexts: &'a contexts::Report,
}

/// The text of [`PATH`].
fn record(tag: &str, commit: &str, rules: &Rules, covered: &Covered<'_>) -> String {
    let Covered {
        reduced,
        hit,
        pairs,
        seen,
        contexts,
    } = *covered;
    let mut out = String::new();
    let flags = paths::cargo_flags(&["coverage"]);
    let _ = write!(
        out,
        "# The rules of gram.y that Parser::parse does not reduce, the error\n\
         # sites of the parser's C (pg_lexer::site::SITES) that it does not hit\n\
         # with PostgreSQL's message and site, the keywords it does not see\n\
         # in a position of their category, and the contexts of rules it can\n\
         # reach and does not (decision D90), on the default inputs of\n\
         # `pg-difftest coverage` ({DEFAULT_SETS}).\n\
         # Written by `cargo run --release -p pg-difftest {flags} --\n\
         # coverage --write`; do not edit. One line per rule, in gram.y's order,\n\
         # by signature; then one per site, in the table's order, by file and\n\
         # line, with its context and message; then one per keyword pair, by\n\
         # the rule that uses the category, in gram.y's order, and the keyword;\n\
         # then, for items, gotos and triples, how many there are, how many\n\
         # Parser::parse can reach and how many it reached, and one line per\n\
         # context not reached: an item and the kernel of its state, a\n\
         # nonterminal and the kernel of the state below it, or a rule, a\n\
         # position in it and the rule there. Decision D90 says why each is\n\
         # not. `coverage` fails when any other rule is not reduced, site not\n\
         # hit, pair not seen or context not reached.\n"
    );
    let _ = writeln!(out, "pin\t{tag}\t{commit}");
    let _ = writeln!(out, "rules\t{}", reduced.len());
    let _ = writeln!(out, "reduced\t{}", reduced.iter().filter(|&&r| r).count());
    for (signature, &reduced) in rules.signatures.iter().zip(reduced) {
        if !reduced {
            let _ = writeln!(out, "not_reduced\t{signature}");
        }
    }
    let _ = writeln!(out, "sites\t{}", hit.len());
    let _ = writeln!(out, "hit\t{}", hit.iter().filter(|&&h| h).count());
    for (site, &hit) in Site::all().zip(hit) {
        if !hit {
            let _ = writeln!(
                out,
                "site_not_hit\t{}\t{}",
                sites::key(site),
                sites::describe(site)
            );
        }
    }
    let _ = writeln!(out, "pairs\t{}", pairs.len());
    let _ = writeln!(out, "seen\t{}", seen.iter().filter(|&&s| s).count());
    for (&pair, &seen) in pairs.iter().zip(seen) {
        if !seen {
            let _ = writeln!(out, "pair_not_seen\t{}", pair_key(pair));
        }
    }
    for (k, kind) in KINDS.iter().enumerate() {
        let [all, _, reachable, reached] = contexts.counts[k];
        let _ = writeln!(out, "{kind}\t{all}");
        let _ = writeln!(out, "{kind}_reachable\t{reachable}");
        let _ = writeln!(out, "{kind}_reached\t{reached}");
        for (key, _) in &contexts.gaps[k] {
            let _ = writeln!(out, "{}\t{key}", contexts::GAP_LINES[k]);
        }
    }
    out
}

/// `ColId: unreserved_keyword\tABORT_P`: the key of a keyword pair in
/// the record, the rule that uses the category and the keyword's token.
fn pair_key((keyword, user): (u16, u16)) -> String {
    let token = Active::rule_signature(keyword)
        .split_once(": ")
        .map_or("", |(_, token)| token);
    format!("{}\t{token}", Active::rule_signature(user))
}

/// `unreserved_keyword: ABORT_P, then ColId: unreserved_keyword`.
fn describe_pair((keyword, user): (u16, u16)) -> String {
    format!(
        "{}, then {}",
        Active::rule_signature(keyword),
        Active::rule_signature(user)
    )
}

/// What [`PATH`] lists.
#[derive(Debug, Default, PartialEq, Eq)]
struct Listed<'a> {
    /// Rules not reduced, by signature.
    not_reduced: Vec<&'a str>,
    /// Sites not hit, by key (`scan.l L742`).
    site_not_hit: Vec<&'a str>,
    /// Keyword pairs not seen, by key ([`pair_key`]).
    pair_not_seen: Vec<&'a str>,
    /// Items, gotos and triples not reached, by key.
    not_reached: [Vec<&'a str>; 3],
}

/// The rules, sites and keyword pairs [`PATH`] lists.
fn read_record(text: &str) -> Result<Listed<'_>, String> {
    let mut listed = Listed::default();
    for (n, line) in text.lines().enumerate() {
        if line.starts_with('#') {
            continue;
        }
        let (key, value) = line
            .split_once('\t')
            .ok_or_else(|| format!("{}: no tab in {line:?}", n + 1))?;
        if let Some(k) = contexts::GAP_LINES.iter().position(|&line| line == key) {
            listed.not_reached[k].push(value);
            continue;
        }
        let counts = KINDS.iter().any(|kind| {
            key.strip_prefix(kind)
                .is_some_and(|rest| COUNTS.contains(&rest))
        });
        match key {
            "pin" | "rules" | "reduced" | "sites" | "hit" | "pairs" | "seen" => {}
            _ if counts => {}
            "not_reduced" => listed.not_reduced.push(value),
            // The key, then the description, which is for the reader.
            "site_not_hit" => listed
                .site_not_hit
                .push(value.split_once('\t').map_or(value, |(key, _)| key)),
            "pair_not_seen" => listed.pair_not_seen.push(value),
            _ => return Err(format!("{}: {key:?} is not a line of this file", n + 1)),
        }
    }
    Ok(listed)
}

/// What changed against the record.
struct Change {
    text: String,
    /// Rules not reduced that the record does not list.
    lost: usize,
}

fn compare(listed: &Listed<'_>, rules: &Rules, reduced: &[bool]) -> Change {
    let mut change = Change {
        text: String::new(),
        lost: 0,
    };
    let listed: HashSet<&str> = listed.not_reduced.iter().copied().collect();
    let mut dropped = 0;
    for (i, &signature) in rules.signatures.iter().enumerate() {
        match (reduced[i], listed.contains(signature)) {
            (false, false) => {
                change.lost += 1;
                let _ = writeln!(change.text, "LOST {}", rules.describe(i));
            }
            (true, true) => {
                dropped += 1;
                let _ = writeln!(change.text, "REDUCED NOW {}", rules.describe(i));
            }
            _ => {}
        }
    }
    let known: HashSet<&str> = rules.signatures.iter().copied().collect();
    for &signature in listed.iter().filter(|s| !known.contains(*s)) {
        dropped += 1;
        let _ = writeln!(change.text, "GONE {signature}: no longer in gram.y");
    }
    let _ = writeln!(
        change.text,
        "coverage: against {PATH}: {} rule(s) lost, {dropped} listed rule(s) to drop{}",
        change.lost,
        if dropped > 0 {
            " (`coverage --write` drops them)"
        } else {
            ""
        }
    );
    change
}

/// [`compare`] for the sites: `hit` is by site, in the order of
/// [`pg_lexer::site::SITES`].
fn compare_sites(listed: &[&str], hit: &[bool]) -> Change {
    let items = Site::all().zip(hit).map(|(site, &hit)| {
        let key = sites::key(site);
        let describe = format!("{key} {}", sites::describe(site));
        (key, describe, hit)
    });
    compare_keyed(listed, items, ["site", "HIT NOW", "a site"])
}

/// [`compare`] for the keyword pairs: `seen` is by pair, in the order of
/// `pairs`.
fn compare_pairs(listed: &[&str], pairs: &[(u16, u16)], seen: &[bool]) -> Change {
    let items = pairs
        .iter()
        .zip(seen)
        .map(|(&pair, &seen)| (pair_key(pair), describe_pair(pair), seen));
    compare_keyed(
        listed,
        items,
        ["keyword pair", "SEEN NOW", "a keyword pair"],
    )
}

/// [`compare`] for the contexts of kind `k` that `Parser::parse` can
/// reach.
fn compare_contexts(listed: &[&str], report: &contexts::Report, k: usize) -> Change {
    let reached = report.reached[k]
        .iter()
        .map(|key| (key.clone(), key.replace('\t', " "), true));
    let gaps = report.gaps[k]
        .iter()
        .map(|(key, describe)| (key.clone(), describe.clone(), false));
    let one = contexts::KINDS_ONE[k];
    let article = if one.starts_with('i') { "an" } else { "a" };
    compare_keyed(
        listed,
        reached.chain(gaps),
        [
            one,
            "REACHED NOW",
            &format!("{article} {one} that Parser::parse can reach"),
        ],
    )
}

/// [`compare`] for a list keyed by text: `items` gives each key, what the
/// output says of it, and whether the run covered it; `words` names the
/// thing, what a covered listed one is, and what a listed key no longer
/// is.
fn compare_keyed(
    listed: &[&str],
    items: impl Iterator<Item = (String, String, bool)>,
    [what, now, gone]: [&str; 3],
) -> Change {
    let mut change = Change {
        text: String::new(),
        lost: 0,
    };
    let set: HashSet<&str> = listed.iter().copied().collect();
    let mut dropped = 0;
    let mut known = HashSet::new();
    for (key, describe, covered) in items {
        match (covered, set.contains(key.as_str())) {
            (false, false) => {
                change.lost += 1;
                let _ = writeln!(change.text, "LOST {describe}");
            }
            (true, true) => {
                dropped += 1;
                let _ = writeln!(change.text, "{now} {describe}");
            }
            _ => {}
        }
        known.insert(key);
    }
    // In the record's order, so that the output is the same in every run.
    for &key in listed.iter().filter(|k| !known.contains(**k)) {
        dropped += 1;
        let _ = writeln!(change.text, "GONE {key}: no longer {gone}");
    }
    let _ = writeln!(
        change.text,
        "coverage: against {PATH}: {} {what}(s) lost, {dropped} listed {what}(s) to drop{}",
        change.lost,
        if dropped > 0 {
            " (`coverage --write` drops them)"
        } else {
            ""
        }
    );
    change
}

/// The sites hit, as [`compare_sites`] takes them.
#[cfg(test)]
fn hits(hit: &[Site]) -> Vec<bool> {
    Site::all().map(|site| hit.contains(&site)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Rules {
        Rules {
            signatures: vec!["a: b", "a: %empty", "b: B"],
            lines: vec![10, 11, 20],
        }
    }

    #[test]
    fn signatures_name_every_rule_once() {
        let rules = Rules::of_grammar();
        assert_eq!(rules.signatures.len(), usize::from(Active::YYNRULES) - 1);
        let mut sorted = rules.signatures.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), rules.signatures.len());
        assert_eq!(rules.signatures[0], "parse_toplevel: stmtmulti");
        assert_eq!(counts().len(), rules.signatures.len());
    }

    /// The rule of `signature`.
    fn rule(signature: &str) -> u16 {
        (2..=Active::YYNRULES)
            .find(|&r| Active::rule_signature(r) == signature)
            .expect("a rule of gram.y")
    }

    #[test]
    fn the_record_reads_back() {
        let mut hit = hits(&[]);
        hit.iter_mut().skip(1).for_each(|h| *h = true);
        let abort = rule("unreserved_keyword: ABORT_P");
        let pairs = [
            (abort, rule("ColId: unreserved_keyword")),
            (abort, rule("ColLabel: unreserved_keyword")),
        ];
        // One triple not reached; every item and goto that Parser::parse
        // can reach is reached.
        let triple = "a: b\t0\tb: %empty";
        let contexts = contexts::Report {
            counts: [[5, 4, 3, 3], [2, 2, 2, 2], [4, 3, 2, 1]],
            gaps: [
                Vec::new(),
                Vec::new(),
                vec![(
                    triple.to_string(),
                    "triple a: b at 0: b: %empty".to_string(),
                )],
            ],
            reached: Default::default(),
            unsound: Vec::new(),
        };
        let text = record(
            "REL_18_7",
            "f5c41f66",
            &rules(),
            &Covered {
                reduced: &[true, false, true],
                hit: &hit,
                pairs: &pairs,
                seen: &[false, true],
                contexts: &contexts,
            },
        );
        let first = Site::all().next().expect("a site");
        assert!(
            text.ends_with(&format!(
                "\npin\tREL_18_7\tf5c41f66\nrules\t3\nreduced\t2\nnot_reduced\ta: %empty\n\
                 sites\t{}\nhit\t{}\nsite_not_hit\t{}\t{}\n\
                 pairs\t2\nseen\t1\npair_not_seen\tColId: unreserved_keyword\tABORT_P\n\
                 items\t5\nitems_reachable\t3\nitems_reached\t3\n\
                 gotos\t2\ngotos_reachable\t2\ngotos_reached\t2\n\
                 triples\t4\ntriples_reachable\t2\ntriples_reached\t1\n\
                 triple_not_reached\t{triple}\n",
                hit.len(),
                hit.len() - 1,
                sites::key(first),
                sites::describe(first)
            )),
            "{text}"
        );
        let key = sites::key(first);
        assert_eq!(
            read_record(&text),
            Ok(Listed {
                not_reduced: vec!["a: %empty"],
                site_not_hit: vec![key.as_str()],
                pair_not_seen: vec!["ColId: unreserved_keyword\tABORT_P"],
                not_reached: [Vec::new(), Vec::new(), vec![triple]],
            })
        );
        assert!(read_record("not_reduced a: b").is_err_and(|e| e.starts_with("1: no tab")));
        assert!(read_record("# x\nreduced_rules\t2").is_err_and(|e| e.starts_with("2: ")));
        assert!(read_record("items_reachables\t2").is_err_and(|e| e.starts_with("1: ")));
    }

    #[test]
    fn contexts_compare_by_key() {
        let report = contexts::Report {
            counts: [[0; 4]; 3],
            gaps: [
                vec![("lost\tone".to_string(), "item lost".to_string())],
                vec![("listed\tone".to_string(), "goto listed".to_string())],
                Vec::new(),
            ],
            reached: [vec!["now\tone".to_string()], Vec::new(), Vec::new()],
            unsound: Vec::new(),
        };
        // An item reached now, an item lost, and two listed that are no
        // longer items that Parser::parse can reach.
        let change = compare_contexts(&["gone\ttwo", "now\tone", "gone\tone"], &report, 0);
        assert_eq!(change.lost, 1, "{}", change.text);
        assert_eq!(
            change.text,
            format!(
                "REACHED NOW now one\n\
                 LOST item lost\n\
                 GONE gone\ttwo: no longer an item that Parser::parse can reach\n\
                 GONE gone\tone: no longer an item that Parser::parse can reach\n\
                 coverage: against {PATH}: 1 item(s) lost, 3 listed item(s) to drop \
                 (`coverage --write` drops them)\n"
            )
        );
        // A goto not reached that the record lists is neither lost nor to
        // drop.
        let change = compare_contexts(&["listed\tone"], &report, 1);
        assert_eq!(change.lost, 0);
        assert_eq!(
            change.text,
            format!("coverage: against {PATH}: 0 goto(s) lost, 0 listed goto(s) to drop\n")
        );
    }

    #[test]
    fn only_sites_neither_hit_nor_listed_fail() {
        use pg_lexer::site::{gram_y, scan_l};
        let mut hit = hits(&[scan_l::L742]);
        hit.iter_mut().for_each(|h| *h = !*h);
        // Everything but L742 and L1236 is hit; L742 is listed, so is a
        // site that is not one, and a site that is hit.
        hit[Site::all().position(|site| site == scan_l::L1236).unwrap()] = false;
        // The record names a site by its file and its line in the build's
        // major, which a constant's name gives in PostgreSQL 18 only
        // (decision D74): in 19, scan_l::L742 is on line 717.
        let (unterminated, not_a_site) = (scan_l::L742.to_string(), {
            let line = scan_l::L742.line() + 1;
            assert_eq!(Site::find("scan.l", line), None);
            format!("scan.l L{line}")
        });
        let change = compare_sites(
            &[
                unterminated.as_str(),
                not_a_site.as_str(),
                &gram_y::L19041.to_string(),
            ],
            &hit,
        );
        assert_eq!(change.lost, 1, "{}", change.text);
        assert_eq!(
            change.text,
            format!(
                "HIT NOW {} insertSelectOptions: multiple ORDER BY clauses not allowed\n\
                 LOST {} scanner_yyerror: %s at or near \"%s\"\n\
                 GONE {not_a_site}: no longer a site\n\
                 coverage: against {PATH}: 1 site(s) lost, 2 listed site(s) to drop \
                 (`coverage --write` drops them)\n",
                gram_y::L19041,
                scan_l::L1236,
            )
        );
    }

    #[test]
    fn only_pairs_neither_seen_nor_listed_fail() {
        let abort = rule("unreserved_keyword: ABORT_P");
        let absent = rule("unreserved_keyword: ABSENT");
        let col_id = rule("ColId: unreserved_keyword");
        let pairs = [(abort, col_id), (absent, col_id)];
        let change = compare_pairs(
            &[
                "ColId: unreserved_keyword\tABORT_P",
                "ColId: unreserved_keyword\tNO_SUCH_KEYWORD",
            ],
            &pairs,
            &[true, false],
        );
        assert_eq!(change.lost, 1, "{}", change.text);
        assert_eq!(
            change.text,
            format!(
                "SEEN NOW unreserved_keyword: ABORT_P, then ColId: unreserved_keyword\n\
                 LOST unreserved_keyword: ABSENT, then ColId: unreserved_keyword\n\
                 GONE ColId: unreserved_keyword\tNO_SUCH_KEYWORD: no longer a keyword pair\n\
                 coverage: against {PATH}: 1 keyword pair(s) lost, 2 listed keyword pair(s) \
                 to drop (`coverage --write` drops them)\n"
            )
        );
    }

    #[test]
    fn only_rules_neither_reduced_nor_listed_fail() {
        let listed = |not_reduced| Listed {
            not_reduced,
            ..Listed::default()
        };
        let change = compare(
            &listed(vec!["a: %empty", "c: C"]),
            &rules(),
            &[false, true, false],
        );
        assert_eq!(change.lost, 2, "{}", change.text);
        assert_eq!(
            change.text,
            format!(
                "LOST gram.y L10: a: b\n\
                 REDUCED NOW gram.y L11: a: %empty\n\
                 LOST gram.y L20: b: B\n\
                 GONE c: C: no longer in gram.y\n\
                 coverage: against {PATH}: 2 rule(s) lost, 2 listed rule(s) to drop \
                 (`coverage --write` drops them)\n"
            )
        );
        let same = compare(&listed(vec!["a: %empty"]), &rules(), &[true, false, true]);
        assert_eq!(same.lost, 0);
        assert!(
            same.text
                .ends_with(": 0 rule(s) lost, 0 listed rule(s) to drop\n")
        );
    }

    #[test]
    fn the_table_counts_rules_only_one_set_reduces() {
        let set = |set, reduced: [bool; 3]| SetRules {
            set,
            statements: 2,
            reduced: reduced.to_vec(),
            read: Duration::from_millis(10),
            parse: Duration::from_millis(20),
        };
        let sets = [
            set("golden", [true, false, false]),
            set("corpus", [true, true, false]),
        ];
        let mut out = String::new();
        table(&mut out, &sets, &[true, true, false]);
        let rows: Vec<Vec<&str>> = out
            .lines()
            .map(|l| l.split_whitespace().collect())
            .collect();
        assert_eq!(rows[1], ["golden", "2", "1", "0", "0.01", "0.02"]);
        assert_eq!(rows[2], ["corpus", "2", "2", "1", "0.01", "0.02"]);
        assert_eq!(rows[3], ["all", "4", "2", "0.02", "0.04"]);
    }
}
