//! `sentences`: generate test statements from the automaton itself, and
//! from the corpus with keywords swapped or fragments spliced.
//!
//! ```text
//! cargo run -p pg-difftest -- sentences
//!     [--set rules|actions|depth|mutations|splices|errors|contexts|walks|
//!            accepted|spellings|operands|chains]
//!     [--seed N] [--count N] [--states FILE] [--out FILE|-] [--check]
//!     [--jobs N]
//! ```
//!
//! Because the parser *is* Bison's automaton, the best generator is the
//! automaton: for every rule, every (state, lookahead) action and every
//! precedence-resolved conflict, derive a short token sentence that reaches
//! it, then write each token canonically (IDENT as `x`, ICONST as `1`,
//! SCONST as `'s'`, keywords as themselves). The result is a deterministic
//! corpus of short statements in which every rule of gram.y is reduced
//! (docs/design.md, "Corpora, generators and coverage counters").
//!
//! | Module | What it does |
//! |---|---|
//! | `automaton` | the rules, rows and gotos read from the generated tables, and each state's LR(0) items, reconstructed and checked against them |
//! | `derive` | shortest yields (a fixpoint), shortest paths from state 0, completions to accept, the lookaheads each state can decide on (another fixpoint), and an exact replay of the tables, which can record the contexts of each reduction |
//! | `reach` | which contexts of rules (items, goto edges, triples) some input can reach, in the tables and in `Parser::parse` |
//! | `generate` | plans for each target, kept only if the replay and the lookahead filter agree; for contexts, `Parser::parse` too, and repairs |
//! | `render` | tokens to SQL text: kwlist.h spellings, canonical literals, other spellings (`U&"x"`, `UESCAPE`, `!=`), and the filter's rewrites |
//! | `mutate` | corpus statements with one keyword swapped for one of the same or another category |
//! | `splices` | corpus statements with one node of their derivation replaced by another statement's fragment for the same nonterminal ([`crate::splice`]) |
//! | `walks` | statements that seeded walks of the tables write ([`crate::walk`]) |
//! | `source` | the statements written by hand, and the statements of other sets as tokens that the next three replace |
//! | `spellings` | statements again, with names that need quotes and operators of every shape |
//! | `operands` | each form of an expression, in parentheses, in place of `$1` in other statements |
//! | `chains` | a long chain of each left-recursive rule |
//! | `validate` | the oracle's lexer, recognizer and `raw_parser`, and our driver on the oracle's tokens and on `pg_lexer`'s |
//!
//! ## Sets
//!
//! * `rules` (the default): for every rule, the shortest sentence the
//!   tables accept that reduces it, plus one sentence per other spelling.
//!   For PG 18: 2,677 statements; every rule is reduced, `opt_with:
//!   WITH_LA` only in a rejected one (`alter role x with ordinality`).
//! * `actions`: one sentence per (state, lookahead) action of the tables,
//!   which includes every precedence-resolved conflict (an explicit entry,
//!   or a terminal an item could shift where the row reduces by default),
//!   plus each state's default reduction; then `rules` for whatever those
//!   missed. Explicit error entries (`%nonassoc`) give sentences the
//!   automaton rejects. For PG 18: 477,428 targets and 470,063
//!   statements. 846 targets no text can reach, because the lookahead
//!   filter decided the token before them (`Miss::Unlexable`: anything
//!   but `BETWEEN`, `IN`, ... after `NOT_LA`), and 16 only rejected
//!   sentences reach (`WITH_LA` in role and database options).
//!   `--states FILE` takes only the actions that a file of `cargo xtask
//!   automaton-diff --states` names, the ones that changed between two
//!   grammars (TODO.md item 34, decision D94), and not the rules after
//!   them: a state and its lookaheads per line, by Bison's names, `*` for
//!   all of a state's and `$default` for its default reduction, after a
//!   comment that names the gram.y by its SHA-256, which must be this
//!   build's (`Generator::targets_of_file`). For 18.7 to 19.0: 7,082
//!   targets in 130 states, and 6,559 statements, which reach 6,649 of
//!   them; the other 433 are state 5,759's, after `FORMAT_LA`, which the
//!   filter returns only before `JSON` (parser.c L197-L202 at REL_19_0).
//! * `depth`: the stack limit (`YYMAXDEPTH`, 10,000 states). For each
//!   cycle of one or two transitions that leaves the stack deeper on
//!   every turn (`(`, `-`, `not`, `case`, `x [`, `+ (`, ...), the deepest
//!   sentence the tables accept, and the same with one more turn, which
//!   exhausts the stack ("memory exhausted at or near ..."). The count is
//!   estimated from two short replays, then settled by replaying around
//!   it. For PG 18: 111 cycles, 222 statements of 20 KB to 250 KB.
//! * `mutations`: statements of the regression corpus with one keyword
//!   replaced by another, of the same category or another (unreserved,
//!   col_name, type_func_name, reserved), made by a seeded generator
//!   (`mutate` module docs). `--seed` (default 0) and `--count` (default
//!   four per keyword: 1,976 for PG 18, so that every keyword is put once
//!   where a keyword of each category stood) choose them; from 16 on,
//!   every pair of categories has a mutant, or the command fails. They
//!   need the corpus, from the oracle's source tree in the cache
//!   ([`crate::corpus`]). For PG 18 with the defaults: 1,976 statements
//!   from 51,558 sources, every keyword in the corpus replaced at least
//!   once; the oracle's automaton accepts 442 of them.
//! * `splices`: statements of the regression corpus with the text of one
//!   node of their derivation replaced by a fragment of another statement
//!   for the same nonterminal (TODO.md item 31, decision D92; [`crate::splice`]
//!   says what fragments and sites are, the `splices` module how the set
//!   is made). An empty node, an optional clause left out, can take a
//!   clause, and a node can be emptied. A seeded generator picks them:
//!   `--seed` (default 0) and `--count` (default eight for each
//!   nonterminal that has a site and two fragments, every one of them in
//!   turn before any twice). For PG 18 with the defaults: from 50,194
//!   sources of up to 256 bytes, 536,586 fragments of up to 256 bytes,
//!   588 nonterminals, 4,645 statements (3,569 with a node's text
//!   replaced, 1,017 with an empty node filled, 59 with a node emptied);
//!   the oracle's automaton accepts every one, and `raw_parser`'s actions
//!   reject 46. PG 19: 4,711 from 53,308 sources, 595 nonterminals.
//! * `errors`: statements the automaton rejects, for each state and
//!   token. For each state but the final one, the cheapest path to it
//!   written out, then each token (or the end of the input) that the
//!   tables reject after the reductions it causes, unless the lookahead
//!   filter would read the text as other tokens. Two such sentences that
//!   reduce the same rules and then fail in the same state run the same
//!   code, but for the token they fail on, so the set keeps one, ending
//!   in the token it has used least so far. The tokens each state can
//!   decide on, over every input, come from a fixpoint over the tables
//!   (`derive::Lookaheads`): a state whose row rejects one of them must
//!   reject the last token of some statement, written another way if the
//!   cheapest path cannot (`drop database x` writes `opt_with` as nothing,
//!   which the tables reduce only on the `(` that comes next, so the path
//!   becomes `drop database x with`), and the replay must reject nothing
//!   that the fixpoint did not foresee; otherwise the command fails. For
//!   PG 18: of 3,458,532 (state, token) pairs, the tables reject
//!   2,651,246, which give 5,682 statements; 2,386 states reject the last
//!   token of one, 7 of them after a path written another way, and every
//!   token that has a text, and the end of the input, ends one.
//!   The rows of 15 other states reject tokens that no input brings them.
//! * `contexts`: one sentence for each context of a rule that
//!   `Parser::parse` can reach and no sentence before it reached (decision
//!   D90): the triples of a rule, a position of a nonterminal in it and a
//!   rule of that nonterminal, then the items of each state's kernel, then
//!   the goto edges. The `reach` module says which can be reached, and
//!   `generate`'s docs how a sentence is made ("Contexts"): what counts is
//!   what `Parser::parse` reaches before an action raises an error, as
//!   `pg-difftest coverage` counts it. For PG 18: of the 22,429 triples,
//!   15,493 items and 16,541 goto edges it can reach, 27,691 statements
//!   (19,199 made for triples, 626 for items and 7,866 for goto edges)
//!   reach all but 10 triples. For each of those, an action reads a word
//!   that a sentence writes as `x`: a role option, a policy's `AS`, a hash
//!   partition's bound and a JSON encoding (`inputs/recognizer.txt` and
//!   the corpus reach them). On 263 statements, `Parser::parse` stops at
//!   an action short of the target; beside 253 of them is a repaired one
//!   that reaches it. 10 targets only rejected sentences reach, `WITH_LA`
//!   before `ORDINALITY`, as for `rules`.
//! * `walks`: statements that seeded walks of the tables write (TODO.md
//!   item 6; [`crate::walk`] says what a walk is, the `walks` module how
//!   the set is made). A walk takes one token at a time, each one of
//!   those that the tables shift next, with bytes from a seeded generator
//!   choosing among them and among their spellings, then ends with the
//!   cheapest completion. `--seed` (default 0) and `--count` (default
//!   2,048) choose the walks, in the default parse mode; a walk whose text
//!   an earlier one wrote is not kept.
//!
//! The next four are for `pg-difftest deparse`, which prints the tree of each
//! statement (decision D101). The sentences of `rules`, `actions` and
//! `contexts` have `x` for each `IDENT`, `||` for each `Op` and `$1` for
//! nearly every operand, so a printer that forgets the quotes of a name, the
//! space beside an operator or a pair of parentheses prints most of them as
//! it should. To the tables these four are little new: a keyword in quotes is
//! an `IDENT`, as `x` is.
//!
//! * `accepted`: statements written by hand that PostgreSQL accepts, for
//!   the rules whose sentence in `rules` an action rejects, 58 for PG 18
//!   and 59 for PG 19, and for names and operands that the other sets
//!   may lack (`inputs/accepted.txt`, which also names the rules that no
//!   accepted statement reduces; the `source` module). 64 statements, one
//!   of which PG 18 rejects.
//! * `spellings`: the sentences of `rules` and `accepted`, and some of
//!   `contexts` and `actions`, again, with every keyword, in quotes, in
//!   each place that takes any name, as a name and as a function's, and
//!   with operators of every shape (`spellings` module docs, which also say
//!   what it leaves out). For PG 18: 474,888 statements, which write 12,409
//!   others again, with 1,487 places of a name and 21 of an operator.
//!   PG 19: 484,695 from 12,457.
//! * `operands`: each form of an expression, in parentheses, in each place
//!   that takes any expression, and at an end of a form that is an operand
//!   itself (`operands` module docs, which also say what it leaves out).
//!   For PG 18: 190 forms, 358 places and 87,400 statements; 87,860 for
//!   PG 19.
//! * `chains`: a chain of 10,000 links of each left-recursive rule that
//!   makes one, more than Bison's stack takes if a text has a parenthesis
//!   for each link (`chains` module docs). For PG 18: 166 statements of
//!   up to 520 KB, 167 for PG 19.
//!
//! The parse modes are covered by parsing in the mode rather than writing
//! its token: a sentence that starts with `MODE_TYPE_NAME` is the rest of
//! the sentence, parsed with `RawParseMode::TypeName`.
//!
//! ## Records
//!
//! `--out` writes one statement per line (`-` for stdout), after `#`
//! comment lines. Four columns, separated by one tab each (aligned with
//! spaces here):
//!
//! ```text
//! <mode>      <expect>  <target>                 <sql>
//! default     accept    rule 33                  alter table x drop x
//! type_name   accept    rule 1937                setof x
//! default     reject    rule 149                 alter role x with ordinality
//! default     accept    state 211 '<'            alter operator < ( x ) set schema x
//! default     reject    state 3358 '<'           select $1 <= $1 <
//! default     reject    error 1378 COLON_EQUALS  select x :=
//! default     reject    error 2 "end of file"    alter
//! default     reject    error 1938 RESET         drop database x with reset
//! ```
//!
//! `mode` is `default`, `type_name`, `plpgsql_expr` or
//! `plpgsql_assign1`..`3`; `expect` is what gram.y's automaton does with
//! the tokens (an action may still reject an accepted statement);
//! `target` says what the sentence was made for (`rule N`,
//! `state N <lookahead>`, `state N default`, `variant <name>`,
//! `depth N xK`: the path to state N, then K turns of a cycle from it,
//! `error N <token>`: a path to state N, then a token the tables reject,
//! `"end of file"` for the end of the input, or a context of rule R:
//! `item S R:D`, its item with D symbols before the dot in state S, `goto
//! S <nonterminal>`, the goto edge from state S, or `triple R:P C`, rule
//! R with the nonterminal at position P built by rule C).
//! The SQL never contains a tab or a newline, and may be empty (rule 2,
//! `parse_toplevel: stmtmulti` with an empty statement).
//!
//! The mutants' SQL comes from psql scripts and may hold tabs and
//! newlines, so for `mutations` it is quoted, as golden files quote an
//! input (`pg_lexer::dump::write_quoted`), and the target is `mutation
//! N:B old>new`: statement N of the corpus (from 0, in the order of
//! `target/pg-difftest/corpus/pg18-regress.jsonl`), whose keyword `old`
//! at byte B became `new`:
//!
//! ```text
//! default     accept    mutation 21953:7 json_object>simple     "SELECT simple('{a,b,c}');"
//! default     reject    mutation 245:39 group>binary            "explain (costs off) select y,z from t2 binary by y,z;"
//! default     accept    mutation 35688:9 verbose>current_schema "explain (current_schema, costs off)\nselect * from testrngfunc();"
//! ```
//!
//! For `splices` the SQL is quoted too, and the target is `splice
//! N:B-E symbol<M:B-E`: statement N's bytes B to E, a node of nonterminal
//! `symbol`, replaced by statement M's bytes B to E:
//!
//! ```text
//! default     accept    splice 42177:18-18 opt_restart_seqs<46795:20-36 "TRUNCATE mcv_lists RESTART IDENTITY;"
//! default     accept    splice 907:16-19 all_Op<32805:16-19            "CREATE OPERATOR <<< ( leftarg = int4, rightarg = int4, procedure = int4pl );"
//! ```
//!
//! For `walks`, the target is `walk S:I`, walk I of seed S, which
//! `--seed S --count I+1` writes again:
//!
//! ```text
//! default     accept    walk 0:17                release old ; ( select )
//! default     accept    walk 0:55                do U&'d\0061t\+000061' ;
//! default     accept    walk 0:216               show label ; copy boolean ( xmltable ) from program stdout
//! ```
//!
//! For `accepted`, the target is the statement's line in its file, for
//! `operands`, `operand F in P`, a form of rule F for an operand of rule
//! P, and for `chains`, `chain N`, links of rule N. A statement of
//! `spellings` has the target of the one that it writes again:
//!
//! ```text
//! default     accept    accepted.txt:20          ALTER ROLE app CREATEDB NOLOGIN
//! default     accept    operand 2058 in 1636     delete from x returning ( $1 isnull )
//! default     accept    triple 503:4 550         create domain x x check ( "nested" ) no inherit
//! ```
//!
//! Other commands can take the same records, the SQL unquoted, in memory
//! from [`corpus`] (and [`mutations`], [`splices`] and [`walks`], for
//! another seed or count).
//!
//! ## Generated, not checked in
//!
//! The sentences are a pure function of the generated tables, kwlist.h and
//! this code (the mutations and the splices also of the corpus, the seed
//! and the count; the walks of the seed and the count; the sets for
//! `deparse` of `inputs/accepted.txt`), and are quick to
//! derive (`rules`: 0.2 s in a release build, 3 s in a debug one;
//! `actions` and `depth`: about 5 s in a release build; `mutations`:
//! 0.5 s, most of it splitting the corpus; `splices`: 1 s; `errors`:
//! 0.8 s in a release build, 7 s in a debug one; `contexts`: 3.2 s in a
//! release build, with the analysis; `walks`: 1.2 s in a release build,
//! 15 s in a debug one; `spellings`: 5 s in a release build, a minute in
//! a debug one; `operands` and `chains`: under a second in a release
//! build), so they are generated when needed rather than
//! checked in.
//! Nothing then has to be kept fresh: `cargo xtask check-fresh` already
//! guards the tables, and a checked-in copy could only be regenerated with
//! this code anyway, never with the oracle, whose verdicts belong in a
//! baseline instead.
//!
//! ## `--check`
//!
//! Without the `oracle` feature, `--check` runs our driver over every
//! sentence, on the intended tokens and on `pg_lexer`'s, and compares its
//! verdict and reductions with the plan's. With it, the sentences also go
//! through the oracle (`validate` module docs), in the pool of `--jobs`
//! oracle processes (one per CPU by default; decision D22), where a
//! sentence whose process dies is "not comparable": counted by why and
//! listed, and a failure, since no sentence is known to crash the oracle
//! and each must be compared (TODO.md item 28, decision D113). The run
//! also fails if any sentence lexes to other tokens than
//! intended, if the oracle and our driver (on either token stream)
//! disagree on a verdict, or if, where both reject, their errors differ
//! (SQLSTATE, message, detail, hint or cursor); errors that actions raise
//! for accepted sentences are counted and listed, not failures, but in the
//! four sets made for the deparser an action may raise only the errors of
//! `DEPARSER_ACTION_ERRORS`, since `deparse` leaves such a sentence out.
//! For `mutations`, a table then shows how many mutants the oracle's
//! automaton accepts for each pair of categories, and for `splices`, a line
//! how many splices of each kind it accepts.

pub(crate) mod automaton;
mod chains;
mod derive;
mod generate;
mod mutate;
mod operands;
mod reach;
mod render;
mod source;
mod spellings;
mod splices;
mod validate;
mod walks;

use std::fmt::Write as _;
use std::io::Write as _;
use std::time::Instant;

use pg_grammar_tables::Active;
use pg_grammar_tables::Grammar;

pub(crate) use derive::{Context, Machine, Step, Yields, complete, complete_via};
pub(crate) use generate::Generator;
pub use generate::{Sentence, Set, Target};
pub(crate) use mutate::filtered_kinds;
pub(crate) use reach::{KINDS, kind};
pub use render::Mode;
pub(crate) use render::Renderer;

use crate::pool::Pool;
use crate::walk::Walker;
use automaton::Automaton;
use generate::Miss;

/// How many entries of a list the summary shows.
const LIST: usize = 40;

/// The errors that an action may raise for a statement of a set made for
/// the deparser, which `deparse` leaves out: `spellings` writes the role
/// `"none"`, which `RoleSpec` refuses (gram.y L17515-L17522). Another one
/// fails `--check`, so that a change after which `deparse` tries fewer of
/// their statements is seen (decision D101).
const DEPARSER_ACTION_ERRORS: [&str; 1] = ["42939 role name \"none\" is reserved"];

/// The errors that actions raised for statements of `set`, by message, that
/// it may not have, with how many statements each.
fn unexpected_action_errors(
    set: Set,
    errors: &std::collections::BTreeMap<String, Vec<usize>>,
) -> Vec<(&str, usize)> {
    if !matches!(
        set,
        Set::Accepted | Set::Spellings | Set::Operands | Set::Chains
    ) {
        return Vec::new();
    }
    let unexpected = |message: &&String| !DEPARSER_ACTION_ERRORS.contains(&message.as_str());
    errors
        .iter()
        .filter(|(message, _)| unexpected(message))
        .map(|(message, which)| (message.as_str(), which.len()))
        .collect()
}

/// One statement of the generated corpus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub mode: Mode,
    /// Whether gram.y's automaton accepts the statement.
    pub accept: bool,
    /// What the sentence was made for, as in the records' third column.
    pub target: String,
    pub sql: String,
}

impl Mode {
    /// The oracle's name for the mode.
    pub fn oracle(self) -> pg_oracle::RawParseMode {
        match self {
            Mode::Default => pg_oracle::RawParseMode::Default,
            Mode::TypeName => pg_oracle::RawParseMode::TypeName,
            Mode::PlpgsqlExpr => pg_oracle::RawParseMode::PlpgsqlExpr,
            Mode::PlpgsqlAssign1 => pg_oracle::RawParseMode::PlpgsqlAssign1,
            Mode::PlpgsqlAssign2 => pg_oracle::RawParseMode::PlpgsqlAssign2,
            Mode::PlpgsqlAssign3 => pg_oracle::RawParseMode::PlpgsqlAssign3,
        }
    }
}

/// The generated corpus, for other commands (`check`, M3).
/// [`Set::Mutations`] and [`Set::Splices`] read the regression corpus
/// from the oracle's source tree ([`crate::corpus::regress`]) and use the
/// default seed and count; [`mutations`] and [`splices`] take others.
/// [`Set::Walks`] uses the default seed and count too, and [`walks`]
/// takes others.
pub fn corpus(set: Set) -> Result<Vec<Record>, String> {
    if set == Set::Mutations {
        return mutations(mutate::SEED, mutate::default_count());
    }
    if set == Set::Splices {
        return splices(splices::SEED, None);
    }
    if set == Set::Walks {
        return walks(walks::SEED, walks::COUNT);
    }
    let a = Automaton::gram_y()?;
    let g = Generator::new(&a)?;
    let sentences = match again(&g, set, &mut String::new())? {
        Some(sentences) => sentences,
        None => g.generate(set).sentences,
    };
    Ok(to_records(&a, &sentences))
}

/// `count` mutants of the regression corpus, made with `seed`
/// (`--set mutations --seed N --count N`).
pub fn mutations(seed: u64, count: usize) -> Result<Vec<Record>, String> {
    let a = Automaton::gram_y()?;
    let statements = crate::corpus::regress()?.statements;
    let m = mutate::generate(&a, &statements, seed, count)?;
    Ok(to_records(&a, &m.sentences))
}

/// Splices of the regression corpus, made with `seed`: `count` of them,
/// or the default count (`--set splices --seed N --count N`).
pub fn splices(seed: u64, count: Option<usize>) -> Result<Vec<Record>, String> {
    let a = Automaton::gram_y()?;
    let statements = crate::corpus::regress()?.statements;
    let m = splices::generate(&a, &statements, seed, count)?;
    Ok(to_records(&a, &m.sentences))
}

/// Walks `0..count` of `seed` (`--set walks --seed N --count N`).
pub fn walks(seed: u64, count: usize) -> Result<Vec<Record>, String> {
    let w = Walker::new()?;
    let m = walks::generate(&w, seed, count)?;
    Ok(to_records(w.automaton(), &m.sentences))
}

/// The sentences of a set that writes others again, or that is written by
/// hand, with its summary; `None` for the other sets.
fn again(
    g: &Generator<'_>,
    set: Set,
    summary: &mut String,
) -> Result<Option<Vec<Sentence>>, String> {
    Ok(Some(match set {
        Set::Accepted => {
            let sentences = source::accepted(g.automaton())?;
            source::summarize(&sentences, summary);
            sentences
        }
        Set::Spellings => {
            let m = spellings::generate(g)?;
            spellings::summarize(&m, summary);
            m.sentences
        }
        Set::Operands => {
            let m = operands::generate(g)?;
            operands::summarize(&m, summary);
            m.sentences
        }
        Set::Chains => {
            let m = chains::generate(g)?;
            chains::summarize(g.automaton(), &m, summary);
            m.sentences
        }
        _ => return Ok(None),
    }))
}

fn to_records(a: &Automaton, sentences: &[Sentence]) -> Vec<Record> {
    sentences
        .iter()
        .map(|s| Record {
            mode: s.mode,
            accept: s.accept,
            target: target_text(a, s.target),
            sql: s.sql.clone(),
        })
        .collect()
}

pub fn run(args: &[String]) -> super::CmdResult {
    let mut set = Set::Rules;
    let mut out: Option<String> = None;
    let mut check = false;
    let mut jobs = Pool::default_jobs();
    let mut seed = None;
    let mut count = None;
    let mut states = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--set" => {
                set = match it.next().map(String::as_str) {
                    Some("rules") => Set::Rules,
                    Some("actions") => Set::Actions,
                    Some("depth") => Set::Depth,
                    Some("mutations") => Set::Mutations,
                    Some("splices") => Set::Splices,
                    Some("errors") => Set::Errors,
                    Some("contexts") => Set::Contexts,
                    Some("walks") => Set::Walks,
                    Some("accepted") => Set::Accepted,
                    Some("spellings") => Set::Spellings,
                    Some("operands") => Set::Operands,
                    Some("chains") => Set::Chains,
                    other => {
                        return Err(format!(
                            "sentences: --set takes rules, actions, depth, mutations, \
                             splices, errors, contexts, walks, accepted, spellings, \
                             operands or chains, not {other:?}"
                        ));
                    }
                }
            }
            "--seed" => {
                seed = Some(
                    it.next()
                        .and_then(|n| n.parse::<u64>().ok())
                        .ok_or("sentences: --seed needs a number")?,
                );
            }
            "--count" => {
                count = Some(
                    it.next()
                        .and_then(|n| n.parse::<usize>().ok())
                        .ok_or("sentences: --count needs a number")?,
                );
            }
            "--out" => {
                out = Some(
                    it.next()
                        .ok_or("sentences: --out needs a file name, or -")?
                        .clone(),
                );
            }
            "--states" => {
                states = Some(
                    it.next()
                        .ok_or("sentences: --states needs a file name")?
                        .clone(),
                );
            }
            "--check" => check = true,
            "--jobs" => {
                jobs = it
                    .next()
                    .and_then(|n| n.parse().ok())
                    .ok_or("sentences: --jobs needs a number")?;
            }
            other => return Err(format!("sentences: unknown argument {other:?}")),
        }
    }
    let from_corpus = matches!(set, Set::Mutations | Set::Splices);
    if !from_corpus && set != Set::Walks && (seed.is_some() || count.is_some()) {
        return Err(
            "sentences: --seed and --count go with --set mutations, splices or walks".into(),
        );
    }
    if states.is_some() && set != Set::Actions {
        return Err("sentences: --states goes with --set actions".into());
    }

    let started = Instant::now();
    let a = Automaton::gram_y()?;
    // With `--out -` the records go to stdout, so the summary goes to stderr.
    let mut summary = String::new();
    // The errors set's promise, broken: reported after the check.
    let mut broken = None;
    let (sentences, title) = if set == Set::Mutations {
        let seed = seed.unwrap_or(mutate::SEED);
        let count = count.unwrap_or_else(mutate::default_count);
        let corpus = crate::corpus::regress()?;
        let m = mutate::generate(&a, &corpus.statements, seed, count)?;
        mutate::summarize(&m, &mut summary);
        let title = format!(
            "--set mutations --seed {seed} --count {count}: {} statements of the \
             {} corpus\n# ({} {}), each with one keyword swapped for another",
            m.sentences.len(),
            corpus.name,
            corpus.tag,
            corpus.commit
        );
        (m.sentences, title)
    } else if set == Set::Splices {
        let seed = seed.unwrap_or(splices::SEED);
        let corpus = crate::corpus::regress()?;
        let m = splices::generate(&a, &corpus.statements, seed, count)?;
        splices::summarize(&m, &mut summary);
        let title = format!(
            "--set splices --seed {seed} --count {}: {} statements of the {} corpus\n# \
             ({} {}), each with one node's text replaced by another statement's for the \
             same nonterminal",
            m.count,
            m.sentences.len(),
            corpus.name,
            corpus.tag,
            corpus.commit
        );
        (m.sentences, title)
    } else if set == Set::Walks {
        let seed = seed.unwrap_or(walks::SEED);
        let count = count.unwrap_or(walks::COUNT);
        let m = walks::generate(&Walker::new()?, seed, count)?;
        walks::summarize(&a, &m, &mut summary);
        let title = format!(
            "--set walks --seed {seed} --count {count}: {} statements that walks of gram.y's \
             automaton wrote\n# ({}, Bison {})",
            m.sentences.len(),
            Active::SOURCE,
            Active::BISON_VERSION
        );
        (m.sentences, title)
    } else if let Some(path) = &states {
        let g = Generator::new(&a)?;
        let text = std::fs::read_to_string(path).map_err(|e| format!("sentences: {path}: {e}"))?;
        let targets = g
            .targets_of_file(&text, Active::GRAM_Y_SHA256)
            .map_err(|e| format!("sentences: {path}: {e}"))?;
        let generated = g.action_sentences(&targets);
        summarize(&g, set, &generated, Some(&targets), &mut summary);
        let title = format!(
            "--set actions --states {path}: {} statements for {} (state, lookahead) actions \
             of gram.y's automaton\n# ({}, Bison {})",
            generated.sentences.len(),
            targets.len(),
            Active::SOURCE,
            Active::BISON_VERSION
        );
        (generated.sentences, title)
    } else {
        let g = Generator::new(&a)?;
        let sentences = match again(&g, set, &mut summary)? {
            Some(sentences) => sentences,
            None => {
                let generated = g.generate(set);
                summarize(&g, set, &generated, None, &mut summary);
                if set == Set::Errors {
                    broken = generated.errors.problem();
                }
                generated.sentences
            }
        };
        let title = format!(
            "--set {}: {} statements {} gram.y's automaton\n# ({}, Bison {})",
            set.name(),
            sentences.len(),
            match set {
                Set::Accepted => "written by hand for rules of",
                _ => "derived from",
            },
            Active::SOURCE,
            Active::BISON_VERSION
        );
        (sentences, title)
    };
    let sentences = &sentences;
    let _ = writeln!(summary, "generated in {:.2?}", started.elapsed());

    if let Some(path) = &out {
        let text = records(&a, &title, from_corpus, sentences);
        if path == "-" {
            std::io::stdout()
                .write_all(text.as_bytes())
                .map_err(|e| format!("sentences: stdout: {e}"))?;
        } else {
            std::fs::write(path, text).map_err(|e| format!("sentences: {path}: {e}"))?;
        }
    }
    if out.as_deref() == Some("-") {
        eprint!("{summary}");
    } else {
        print!("{summary}");
    }
    let broken = broken.map(|why| format!("sentences: {why}"));
    if !check {
        return broken.map_or(Ok(()), Err);
    }

    let started = Instant::now();
    let report = if cfg!(feature = "oracle") {
        validate::with_oracle(&a, sentences, &Pool::new(jobs)?)
    } else {
        validate::without_oracle(&a, sentences)
    };
    let mut text = String::new();
    let failed = describe(&a, set, sentences, &report, states.is_none(), &mut text);
    if set == Set::Mutations {
        mutate::results(sentences, &report, &mut text);
    }
    if set == Set::Splices {
        splices::results(sentences, &report, &mut text);
    }
    let _ = writeln!(text, "checked in {:.2?}", started.elapsed());
    if out.as_deref() == Some("-") {
        eprint!("{text}");
    } else {
        print!("{text}");
    }
    if failed {
        return Err("sentences: the check found differences (listed above)".into());
    }
    crate::pool::any_input(sentences.len(), "sentences").map_err(|e| format!("sentences: {e}"))?;
    broken.map_or(Ok(()), Err)
}

/// What the generator made and what the tables say it covers; `only`:
/// the action targets that `--states` gave.
fn summarize(
    g: &Generator<'_>,
    set: Set,
    generated: &generate::Generated,
    only: Option<&[Target]>,
    out: &mut String,
) {
    let a = g.automaton();
    let sentences = &generated.sentences;
    let rejects = sentences.iter().filter(|s| !s.accept).count();
    let variants = sentences
        .iter()
        .filter(|s| matches!(s.target, Target::Variant(_)))
        .count();
    let mut modes = [0usize; 6];
    for s in sentences {
        modes[s.mode as usize] += 1;
    }
    let _ = writeln!(
        out,
        "sentences ({}): {} statements, {} the automaton rejects, {} other spellings; \
         by mode: {}",
        set.name(),
        sentences.len(),
        rejects,
        variants,
        Mode::ALL
            .iter()
            .zip(modes)
            .map(|(m, n)| format!("{} {n}", m.name()))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let covered = g.coverage(sentences);
    let rules = (2..=a.nrules())
        .filter(|&r| covered[usize::from(r)])
        .count();
    let _ = writeln!(
        out,
        "rules reduced (tables): {rules} of {}",
        usize::from(a.nrules()) - 1
    );
    if set == Set::Actions {
        let all;
        let targets = match only {
            Some(targets) => targets,
            None => {
                all = g.action_targets();
                &all
            }
        };
        let (hit, targets) = g.actions_hit(sentences, targets);
        let _ = writeln!(out, "actions decided (tables): {hit} of {targets} targets");
    }
    if set == Set::Errors {
        let e = &generated.errors;
        let _ = writeln!(
            out,
            "(state, token) pairs: {}, of which the tables reject {}; the filter would \
             rewrite {} of those; states whose path the replay does not follow: {}\n\
             states that reject the last token of a sentence: {} of the {} that can \
             reject one ({} by a path with a node written another way); {} more states \
             have a row that rejects, but no input reaches them with a token they \
             reject; rejections the analysis did not foresee: {}",
            e.pairs,
            e.rejected,
            e.filtered,
            e.unfollowed,
            e.rejecting,
            e.can_reject,
            e.rewritten,
            e.cannot_reject,
            e.unforeseen
        );
        for state in e.missed.iter().take(LIST) {
            let _ = writeln!(out, "  no sentence makes state {state} reject");
        }
    } else {
        let _ = writeln!(
            out,
            "plans dropped because the lookahead filter would rewrite them: {}; \
             targets that needed a node written another way: {}",
            generated.filtered, generated.perturbed
        );
    }
    if set == Set::Contexts {
        let _ = writeln!(
            out,
            "sentences the automaton accepts on which Parser::parse stops short of the \
             target, at an action of PostgreSQL's that raises an error: {}; beside {} of \
             them, a repaired one that reaches it",
            generated.raised, generated.repaired
        );
    }
    let mut by_reason: std::collections::BTreeMap<Miss, Vec<Target>> = Default::default();
    for &(target, miss) in &generated.missed {
        by_reason.entry(miss).or_default().push(target);
    }
    for (miss, targets) in by_reason {
        let _ = writeln!(
            out,
            "targets without an accepted sentence ({miss:?}): {}",
            targets.len()
        );
        for target in targets.iter().take(LIST) {
            let _ = writeln!(out, "  {}", target_text(a, *target));
        }
        if targets.len() > LIST {
            let _ = writeln!(out, "  ...");
        }
    }
}

/// The check's numbers, and whether it failed.
fn describe(
    a: &Automaton,
    set: Set,
    sentences: &[Sentence],
    report: &validate::Report,
    whole: bool,
    out: &mut String,
) -> bool {
    let oracle = cfg!(feature = "oracle");
    let _ = writeln!(
        out,
        "checked {} statements{}",
        report.checked,
        if oracle {
            format!(" against the oracle ({})", pin())
        } else {
            " with our driver only (no oracle feature)".into()
        }
    );
    if oracle {
        let _ = writeln!(
            out,
            "  lexed as intended: {} (dropped: {}; not comparable: {})",
            report.checked - report.lex_mismatch.len() - report.not_comparable.len(),
            report.lex_mismatch.len(),
            report.not_comparable.len()
        );
        let actions: usize = report.action_errors.values().map(Vec::len).sum();
        let _ = writeln!(
            out,
            "  the oracle's automaton accepts {} and rejects {}; raw_parser accepts {}, \
             its actions reject {}",
            report.accepted, report.rejected, report.parse_accepted, actions
        );
        // Most common first; messages that name a token vary a lot.
        let mut errors: Vec<(&String, &Vec<usize>)> = report.action_errors.iter().collect();
        errors.sort_by_key(|&(message, which)| (std::cmp::Reverse(which.len()), message));
        for &(message, which) in errors.iter().take(LIST) {
            let first = &sentences[which[0]];
            let _ = writeln!(
                out,
                "    {} x {message}: e.g. {} {}",
                which.len(),
                first.mode.name(),
                shown(&first.sql)
            );
        }
        if errors.len() > LIST {
            let rest: usize = errors[LIST..].iter().map(|(_, w)| w.len()).sum();
            let _ = writeln!(
                out,
                "    ... {} more messages, {rest} sentences",
                errors.len() - LIST
            );
        }
    }
    // How many sentences the oracle had no answer for, and why.
    if oracle || !report.not_comparable.is_empty() {
        let _ = writeln!(out, "  {}", report.unanswered.line());
    }
    if oracle {
        let _ = writeln!(
            out,
            "  rejected by both: our driver's error equals the recognizer's for {} of {}",
            report.errors_compared - report.error_mismatch.len(),
            report.errors_compared
        );
    }
    let differ: std::collections::BTreeSet<usize> =
        report.ours_mismatch.iter().map(|&(n, _)| n).collect();
    let _ = writeln!(
        out,
        "  on pg_lexer's tokens, our driver agrees with {} for {} of {}",
        if oracle { "the oracle" } else { "the plan" },
        report.ours_compared - differ.len(),
        report.ours_compared
    );
    let unreduced = validate::unreduced(a, report);
    let _ = writeln!(
        out,
        "  rules our driver reduced in sentences it accepted: {} of {}",
        usize::from(a.nrules()) - 1 - unreduced.len(),
        usize::from(a.nrules()) - 1
    );
    // The depth set, the mutations and the actions of some states only
    // (`--states`) do not aim at coverage.
    if whole && matches!(set, Set::Rules | Set::Actions) {
        for (rule, signature) in unreduced.iter().take(LIST) {
            let _ = writeln!(out, "    not reduced: rule {rule} {signature}");
        }
    }
    let unexpected = unexpected_action_errors(set, &report.action_errors);
    for (message, count) in &unexpected {
        let _ = writeln!(
            out,
            "  an action rejects what a set made for the deparser may not have: {count} x {message}"
        );
    }
    let mut failed = !unexpected.is_empty();
    // A sentence whose oracle process died fails too: no sentence is
    // known to crash the oracle, and a run that compared none must not
    // pass (TODO.md item 28, decision D113).
    let lists = [
        (
            "not comparable (the oracle's process died)",
            &report.not_comparable,
            true,
        ),
        ("lexed otherwise", &report.lex_mismatch, true),
        ("recognizer disagrees", &report.recognizer_mismatch, true),
        ("raw_parser disagrees", &report.parse_mismatch, true),
        ("driver disagrees", &report.driver_mismatch, true),
        ("errors differ", &report.error_mismatch, true),
        (
            "driver disagrees on pg_lexer's tokens",
            &report.ours_mismatch,
            true,
        ),
    ];
    for (what, list, fails) in lists {
        if list.is_empty() {
            continue;
        }
        failed |= fails;
        let _ = writeln!(out, "  {what}: {}", list.len());
        for (n, why) in list.iter().take(LIST) {
            let s = &sentences[*n];
            let _ = writeln!(
                out,
                "    {} {} [{}]: {}\n      intended {}",
                s.mode.name(),
                shown(&s.sql),
                target_text(a, s.target),
                brief(why),
                brief(&validate::names(a, &s.tokens))
            );
        }
    }
    failed
}

/// The head and the tail of a text too long for the summary (the depth
/// set's statements).
fn cut(text: &str) -> Option<(&str, &str)> {
    const MAX: usize = 160;
    if text.len() <= MAX {
        return None;
    }
    let mut head = MAX / 2;
    while !text.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = text.len() - MAX / 2;
    while !text.is_char_boundary(tail) {
        tail += 1;
    }
    Some((&text[..head], &text[tail..]))
}

/// A statement for the summary, quoted.
fn shown(text: &str) -> String {
    match cut(text) {
        None => format!("{text:?}"),
        Some((head, tail)) => format!("{head:?} ... {tail:?} ({} bytes)", text.len()),
    }
}

/// Other text for the summary.
fn brief(text: &str) -> String {
    match cut(text) {
        None => text.to_string(),
        Some((head, tail)) => format!("{head} ... {tail} ({} bytes)", text.len()),
    }
}

#[cfg(feature = "oracle")]
fn pin() -> &'static str {
    pg_oracle::pin()
}

#[cfg(not(feature = "oracle"))]
fn pin() -> &'static str {
    ""
}

/// The records, as `--out` writes them (module docs), after `title`;
/// with `quote`, the SQL quoted as golden files quote an input.
fn records(a: &Automaton, title: &str, quote: bool, sentences: &[Sentence]) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# pg-difftest sentences {title}.\n\
         # Columns: mode, expect, target, sql (tab-separated{}).",
        if quote { "; the sql quoted" } else { "" }
    );
    let mut quoted = String::new();
    for s in sentences {
        let sql = if quote {
            quoted.clear();
            pg_lexer::dump::write_quoted(&mut quoted, s.sql.as_bytes());
            &quoted
        } else {
            &s.sql
        };
        let _ = writeln!(
            out,
            "{}\t{}\t{}\t{sql}",
            s.mode.name(),
            if s.accept { "accept" } else { "reject" },
            target_text(a, s.target),
        );
    }
    out
}

/// The third column of a record.
fn target_text(a: &Automaton, target: Target) -> String {
    match target {
        Target::Rule(rule) => format!("rule {rule}"),
        Target::Action(state, Some(t)) => format!("state {state} {}", a.name(t)),
        Target::Action(state, None) => format!("state {state} default"),
        Target::Variant(v) => format!("variant {v:?}"),
        Target::Depth(state, n) => format!("depth {state} x{n}"),
        Target::Error(state, t) => format!("error {state} {}", a.name(t)),
        Target::Context(Context::Item(state, rule, dot)) => format!("item {state} {rule}:{dot}"),
        Target::Context(Context::Goto(state, nt)) => format!("goto {state} {}", a.name(nt)),
        Target::Context(Context::Triple(rule, dot, child)) => {
            format!("triple {rule}:{dot} {child}")
        }
        Target::Mutation {
            statement,
            at,
            from,
            to,
        } => format!(
            "mutation {statement}:{at} {}>{}",
            mutate::keyword_name(from),
            mutate::keyword_name(to)
        ),
        Target::Splice {
            statement,
            start,
            end,
            symbol,
            from: (m, b, e),
        } => format!(
            "splice {statement}:{start}-{end} {}<{m}:{b}-{e}",
            a.name(symbol)
        ),
        Target::Walk { seed, index } => format!("walk {seed}:{index}"),
        Target::Accepted(line) => format!("accepted.txt:{line}"),
        Target::Operand(form, holder) => format!("operand {form} in {holder}"),
        Target::Chain(rule) => format!("chain {rule}"),
    }
}

/// What the unit tests share, built once per test binary: gram.y's
/// automaton and the rules set.
#[cfg(test)]
pub(crate) mod fixture {
    use std::sync::OnceLock;

    use super::automaton::Automaton;
    use super::generate::{Generated, Generator, Set};

    pub(crate) fn gram_y() -> &'static Automaton {
        static A: OnceLock<Automaton> = OnceLock::new();
        A.get_or_init(|| Automaton::gram_y().expect("gram.y's tables"))
    }

    pub(crate) fn rules() -> &'static Generated {
        static G: OnceLock<Generated> = OnceLock::new();
        G.get_or_init(|| {
            Generator::new(gram_y())
                .expect("a generator for gram.y")
                .generate(Set::Rules)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn a_set_made_for_the_deparser_fails_on_another_action_error() {
        let none = DEPARSER_ACTION_ERRORS[0].to_string();
        let other = "42601 unrecognized role option \"x\"".to_string();
        let errors = BTreeMap::from([(none, vec![1, 2]), (other.clone(), vec![3])]);
        let expected = vec![(other.as_str(), 1)];
        for set in [Set::Accepted, Set::Spellings, Set::Operands, Set::Chains] {
            assert_eq!(unexpected_action_errors(set, &errors), expected);
        }
        // The other sets count and list them, and do not fail.
        assert!(unexpected_action_errors(Set::Rules, &errors).is_empty());
        assert!(unexpected_action_errors(Set::Contexts, &errors).is_empty());
    }
}
