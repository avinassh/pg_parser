//! `--set spellings`: the statements of other sets again, with names that
//! need quotes and operators of every shape.
//!
//! `rules`, `actions` and `contexts` write each `IDENT` as `x`, which needs
//! quotes nowhere, and each `Op` as `||`, which is one of many shapes. So a
//! printer that leaves out the quotes that a name needs, or the space that
//! another operator needs, prints nearly all of them as it should.
//!
//! ## Words and places
//!
//! To the grammar, a keyword in quotes is an `IDENT` like `x`, so the
//! tables read a statement the same way whichever of them its names are.
//! The words in place of `x` are every keyword of kwlist.h, in quotes, and
//! [`NAME`]; those in place of `||` are [`OPERATORS`].
//!
//! Whether a keyword needs its quotes depends on where the name stands. A
//! *place* is a position in a rule: of the nearest rule that has more than the
//! name, the symbol that holds it. For the first name of `drop table x . x`,
//! it is position 0 of `any_name: ColId attrs`. Each place takes each word,
//! but where an action knows only a few names, as for a role's options, the
//! name stays. In some places a keyword also depends on what the parser has
//! read: a column in a window's frame can be `between` after `AND`, but not
//! after `ROWS`, where the word starts a `BETWEEN .. AND`. So a place takes,
//! once more in each state of the parser, the keywords that need quotes in
//! that state though others of their category do not.
//!
//! ## Statements
//!
//! ```text
//! rules, accepted     each
//! contexts, actions   those with a name or an operator in a place that has
//!                     fewer than SHARE yet, or in a state that the place
//!                     has not been in, or before a token that changes
//!                     which keywords need quotes in that state; of
//!                     `actions`, those made for a name or an operator as
//!                     the lookahead
//! ```
//!
//! These are also read with `x`, `x ( 1 )` and `|| $1` for each `$1`, so
//! that a column, a function and a prefix operator stand in each place that
//! takes an expression, and with `x ( 1 )` for one name at a time. The set
//! starts from those of all these that `Parser::parse` accepts.
//!
//! First, each name of a statement takes a keyword of each category, then
//! each place, and each place in a state, gives the words that it still
//! lacks to those of its names that have the fewest. A statement is written
//! as often as the name with the most words needs, with another word for
//! each name each time. Where an action refuses a word, as a role called
//! `"public"`, the words of that time are written one at a time instead.
//!
//! What this leaves out:
//!
//! * most pairs of words in one statement;
//! * which of the statements that share a place each word stands in, but
//!   for the keywords that need quotes in one state of the parser alone.
//!   COPY's list of columns, for example, has the rule of GRANT's and gets
//!   only some of the words, though a printer may write it in a place of
//!   its own;
//! * the only column of a PL/pgSQL expression that has a clause too or is
//!   assigned.
//!
//! [`WITHOUT`] has each position of gram.y that takes a name and is no
//! place, and why, by its rule's whole signature. The set is refused if
//! another one is none, as one that a new major adds may be, and if one of
//! its positions takes no name: an exception that explains nothing.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::rc::Rc;

use pg_grammar_tables::{Active, Grammar, RuleId, StateId, SymbolKind};
use pg_lexer::keywords::{self, KeywordCategory};
use pg_parser::Parser;

use super::derive::{Machine, Step};
use super::generate::{Generator, Sentence, Set, Target, dedup};
use super::mutate::CATEGORIES;
use super::render::Mode;
use super::source::{
    Piece, Source, check_places, makes_a_name, parses, pieces, rules_and_accepted, sources, symbols,
};

/// A name that is no keyword and needs its quotes in every place.
const NAME: &str = "\"X \"\"y\"";

/// An operator for each character that one can start with (`op_chars`,
/// scan.l L367), and two that end in `-` and `+`, which only an operator
/// with a character such as `@` can (scan.l L908-L940).
const OPERATORS: [&str; 19] = [
    "~", "!", "@", "#", "&", "|", "`", "?", "+@", "-@", "*@", "/@", "%@", "^@", "<@", ">@", "=@",
    "@-", "@+",
];

/// How many of its names a place shares its words among, if it has as
/// many.
const SHARE: usize = 8;

/// The positions of gram.y that take a name, and are no place: a rule's
/// signature, and the positions in it. One that takes no name fails the set,
/// as one with a place does.
const WITHOUT: &[(&str, &[u16])] = &[
    // PostgreSQL accepts no statement with one of these rules.
    (
        "CreateAssertionStmt: CREATE ASSERTION any_name CHECK '(' a_expr ')' ConstraintAttributeSpec",
        &[2, 5],
    ),
    (
        "limit_clause: LIMIT select_limit_value ',' select_offset_value",
        &[1, 3],
    ),
    (
        "create_extension_opt_item: FROM NonReservedWord_or_Sconst",
        &[1],
    ),
    (
        "AlterEnumStmt: ALTER TYPE_P any_name DROP VALUE_P Sconst",
        &[2],
    ),
    ("oper_argtypes: '(' Typename ')'", &[1]),
    // An action knows only a few names there: a role's options, the
    // strategy of a partitioned table, MODULUS and REMAINDER, the kinds of
    // a policy, XMLTABLE's PATH and JSON's encodings.
    ("OptRoleList: OptRoleList CreateOptRoleElem", &[0, 1]),
    (
        "AlterOptRoleList: AlterOptRoleList AlterOptRoleElem",
        &[0, 1],
    ),
    (
        "CreateRoleStmt: CREATE ROLE RoleId opt_with OptRoleList",
        &[4],
    ),
    (
        "CreateUserStmt: CREATE USER RoleId opt_with OptRoleList",
        &[4],
    ),
    (
        "CreateGroupStmt: CREATE GROUP_P RoleId opt_with OptRoleList",
        &[4],
    ),
    (
        "AlterRoleStmt: ALTER ROLE RoleSpec opt_with AlterOptRoleList",
        &[4],
    ),
    (
        "AlterRoleStmt: ALTER USER RoleSpec opt_with AlterOptRoleList",
        &[4],
    ),
    (
        "PartitionSpec: PARTITION BY ColId '(' part_params ')'",
        &[2],
    ),
    ("hash_partbound_elem: NonReservedWord Iconst", &[0]),
    ("RowSecurityDefaultPermissive: AS IDENT", &[1]),
    ("xmltable_column_option_el: IDENT b_expr", &[0]),
    ("json_format_clause: FORMAT_LA JSON ENCODING name", &[3]),
    // A publication's list starts with TABLE or TABLES IN SCHEMA, not with
    // a name.
    ("pub_obj_list: pub_obj_list ',' PublicationObjSpec", &[0]),
    (
        "CreatePublicationStmt: CREATE PUBLICATION name FOR pub_obj_list opt_definition",
        &[4],
    ),
    (
        "AlterPublicationStmt: ALTER PUBLICATION name ADD_P pub_obj_list",
        &[4],
    ),
    (
        "AlterPublicationStmt: ALTER PUBLICATION name SET pub_obj_list",
        &[4],
    ),
    (
        "AlterPublicationStmt: ALTER PUBLICATION name DROP pub_obj_list",
        &[4],
    ),
    // JSON_TABLE's path is a string constant.
    (
        "json_table: JSON_TABLE '(' json_value_expr ',' a_expr json_table_path_name_opt json_passing_clause_opt COLUMNS '(' json_table_column_definition_list ')' json_on_error_clause_opt ')'",
        &[4],
    ),
    // The lookahead filter gives NOT_LA only before BETWEEN, IN, LIKE,
    // ILIKE and SIMILAR, and FORMAT_LA only before JSON (COPY's options in
    // PostgreSQL 19).
    ("a_expr: NOT_LA a_expr", &[1]),
    #[cfg(not(feature = "pg18"))]
    (
        "copy_generic_opt_elem: FORMAT_LA copy_generic_opt_arg",
        &[1],
    ),
    // Only OVERLAPS takes this ROW, and each of its rows has two
    // expressions.
    ("row: ROW '(' expr_list ')'", &[2]),
    // The only column of a PL/pgSQL expression that has a clause too or is
    // assigned. No statement by hand is one.
    (
        "PLpgSQL_Expr: opt_distinct_clause opt_target_list from_clause where_clause group_clause having_clause window_clause opt_sort_clause opt_select_limit opt_for_locking_clause",
        &[1],
    ),
    (
        "PLAssignStmt: plassign_target opt_indirection plassign_equals PLpgSQL_Expr",
        &[3],
    ),
];

/// The set, and what it is made of.
#[derive(Default)]
pub struct Spellings {
    pub sentences: Vec<Sentence>,
    /// The statements that it writes again.
    pub bases: usize,
    /// The places of names, and of operators: rules, and positions in
    /// them.
    pub places: [HashSet<(RuleId, u16)>; 2],
}

pub fn generate(g: &Generator<'_>) -> Result<Spellings, String> {
    let mut some = sources(&g.generate(Set::Contexts).sentences);
    let tokens = symbols(g.automaton(), ["IDENT", "Op"])?;
    let mut targets = g.action_targets();
    targets.retain(|t| matches!(t, Target::Action(_, Some(t)) if tokens.contains(t)));
    some.extend(sources(&g.action_sentences(&targets).sentences));
    let out = spell(g, &rules_and_accepted(g)?, &some)?;
    let [ident, op] = tokens;
    let [names, operators] = &out.places;
    check_places(g, &[(ident, names), (op, operators)], WITHOUT)?;
    Ok(out)
}

/// The set made of `each` statement and `some`, those with places that
/// need more names (module docs).
fn spell(g: &Generator<'_>, each: &[Source], some: &[Source]) -> Result<Spellings, String> {
    let mut s = Speller::new(g)?;
    for source in each {
        s.read(source, true);
    }
    for source in some {
        s.read(source, false);
    }
    s.share();
    Ok(s.write())
}

/// An index into [`Speller::words`].
type WordId = usize;

/// A place, a position in a rule, of names or of operators; or that place in
/// one state of the parser.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    operator: bool,
    rule: RuleId,
    position: u16,
    state: Option<StateId>,
}

/// The names or operators at a [`Key`], and the words that they have.
struct Group {
    key: Key,
    /// Indexes into [`Speller::slots`].
    slots: Vec<usize>,
    words: HashSet<WordId>,
}

/// A name or an operator of a statement, which takes other words.
struct Slot {
    /// An index into [`Speller::bases`], and the token there.
    base: usize,
    at: usize,
    operator: bool,
    /// Those of its place and of its place in its state, indexes into
    /// [`Speller::groups`].
    groups: [usize; 2],
    /// The keywords that need quotes here though others of their category
    /// do not.
    odd: Rc<[WordId]>,
    words: Vec<WordId>,
}

struct Speller<'g> {
    g: &'g Generator<'g>,
    parser: Parser,
    ident: SymbolKind,
    op: SymbolKind,
    param: SymbolKind,
    /// `x ( 1 )`, and `|| $1`.
    call: Vec<Piece>,
    prefix: Vec<Piece>,
    /// By rule, whether it makes a name of one token.
    is_name: Vec<bool>,
    /// The keywords without their quotes, in kwlist.h's order.
    keywords: Vec<(SymbolKind, KeywordCategory)>,
    /// The keywords, then [`NAME`], then [`OPERATORS`].
    words: Vec<Rc<str>>,
    /// What [`Speller::odd`] found, by place and state and by the token that
    /// comes next.
    odd: HashMap<(Key, SymbolKind), Rc<[WordId]>>,
    ids: HashMap<Key, usize>,
    groups: Vec<Group>,
    slots: Vec<Slot>,
    /// The statements to write again, and how many times.
    bases: Vec<(Source, usize)>,
    /// Their texts.
    seen: BTreeSet<(Mode, String)>,
}

impl<'g> Speller<'g> {
    fn new(g: &'g Generator<'g>) -> Result<Self, String> {
        let a = g.automaton();
        let [ident, op, param, open, one, close] =
            symbols(a, ["IDENT", "Op", "PARAM", "'('", "ICONST", "')'"])?;
        let quoted = keywords::all().iter();
        let quoted = quoted.map(|k| Rc::from(format!("\"{}\"", k.name)));
        let others = [NAME].into_iter().chain(OPERATORS).map(Rc::from);
        Ok(Speller {
            g,
            parser: Parser::new(),
            ident,
            op,
            param,
            call: pieces(&[ident, open, one, close]),
            prefix: pieces(&[op, param]),
            is_name: makes_a_name(a)?,
            keywords: keywords::all()
                .iter()
                .map(|k| (Active::translate(k.token), k.category))
                .collect(),
            words: quoted.chain(others).collect(),
            odd: HashMap::new(),
            ids: HashMap::new(),
            groups: Vec::new(),
            slots: Vec::new(),
            bases: Vec::new(),
            seen: BTreeSet::new(),
        })
    }

    /// Keeps a statement if it is `needed` or adds something, and those
    /// made of it.
    fn read(&mut self, source: &Source, needed: bool) {
        let mut made = vec![source.clone()];
        if source.pieces.iter().any(|p| p.kind == self.param) {
            for put in [&self.call[..1], &self.call, &self.prefix] {
                let replaced = |p: &Piece| match p.kind == self.param {
                    true => put.to_vec(),
                    false => vec![p.clone()],
                };
                made.push(Source {
                    target: source.target,
                    pieces: source.pieces.iter().flat_map(replaced).collect(),
                });
            }
        }
        for (n, source) in made.iter().enumerate() {
            if !self.keep(source, needed && n == 0) {
                continue;
            }
            for (at, piece) in source.pieces.iter().enumerate() {
                if piece.kind == self.ident {
                    let mut call = source.clone();
                    let arguments = self.call[1..].iter().cloned();
                    call.pieces.splice(at + 1..at + 1, arguments);
                    self.keep(&call, false);
                }
            }
        }
    }

    /// Keeps a statement if it is `needed`, or if one of its names or
    /// operators stands in a place that has few of them, or in a state that
    /// the place has not been in, or has not been in with the same
    /// keywords that need quotes.
    fn keep(&mut self, source: &Source, needed: bool) -> bool {
        let tokens = source.tokens();
        let mut slots = Vec::new();
        for (at, key) in self.stands(&tokens) {
            let next = tokens.get(at + 1).copied().unwrap_or(0);
            let odd = match self.odd.get(&(key, next)) {
                Some(odd) => odd.clone(),
                None => {
                    let odd = match key.operator {
                        true => Rc::default(),
                        false => self.odd(&tokens, at),
                    };
                    self.odd.insert((key, next), odd.clone());
                    odd
                }
            };
            slots.push(Slot {
                base: self.bases.len(),
                at,
                operator: key.operator,
                groups: [Key { state: None, ..key }, key].map(|key| self.group(key)),
                odd,
                words: Vec::new(),
            });
        }
        let adds = slots.iter().any(|slot| {
            let [place, state] = slot.groups.map(|g| &self.groups[g].slots);
            let mut same = state.iter().filter(|&&s| self.slots[s].odd == slot.odd);
            place.len() < SHARE || same.next().is_none()
        });
        if !(needed || adds) {
            return false;
        }
        let whole = source.sentence(self.g);
        if !parses(&mut self.parser, &whole) || !self.seen.insert((whole.mode, whole.sql)) {
            return false;
        }
        for slot in slots {
            // Where an action compares the name with words of its own, as a
            // role's option, it takes no other.
            let other = self.spelled(source, &[(slot.at, self.keywords.len())]);
            if !slot.operator && !parses(&mut self.parser, &other) {
                continue;
            }
            for g in slot.groups {
                self.groups[g].slots.push(self.slots.len());
            }
            self.slots.push(slot);
        }
        self.bases.push((source.clone(), 0));
        true
    }

    /// Where the names and operators of a statement stand; nothing if the
    /// tables reject it.
    fn stands(&self, tokens: &[SymbolKind]) -> Vec<(usize, Key)> {
        let a = self.g.automaton();
        let Some(e) = self.g.derivation(tokens) else {
            return Vec::new();
        };
        let mut m = Machine::new(a);
        let mut out = Vec::new();
        for (at, &t) in tokens.iter().enumerate() {
            if [self.ident, self.op].contains(&t) {
                let key = |(n, position): (usize, u16)| Key {
                    operator: t == self.op,
                    rule: e.nodes[n].rule,
                    position,
                    state: m.stack().last().copied(),
                };
                out.extend(e.place(a, at).map(|place| (at, key(place))));
            }
            m.feed(t);
        }
        out
    }

    /// The keywords that need quotes in the place of the name `tokens[at]`
    /// though others of their category do not. A keyword needs them where,
    /// without them, the tables reject it or read the statement another
    /// way, or the lookahead filter makes other tokens of it and the one
    /// beside it.
    fn odd(&self, tokens: &[SymbolKind], at: usize) -> Rc<[WordId]> {
        let next = tokens.get(at + 1).copied().unwrap_or(0);
        let mut m = Machine::new(self.g.automaton());
        for &t in &tokens[..at] {
            m.feed(t);
        }
        let (mark, from) = (m.mark(), m.reductions.len());
        let mut read = |token: SymbolKind| {
            let shifted = m.feed(token) != Step::Rejected && m.feed(next) != Step::Rejected;
            let rules = m.reductions[from..].iter().copied();
            let rules = rules.filter(|&r| !self.is_name[usize::from(r)]);
            let out = shifted.then(|| (m.stack().to_vec(), rules.collect::<Vec<_>>()));
            m.rewind(&mark);
            out
        };
        let r = self.g.renderer();
        let name = read(tokens[at]);
        let quotes: Vec<bool> = self
            .keywords
            .iter()
            .map(|&(t, _)| {
                let before = at.checked_sub(1).map(|b| tokens[b]);
                let stays = before.is_none_or(|b| r.stays(b, t)) && r.stays(t, next);
                !stays || read(t) != name
            })
            .collect();
        let all = CATEGORIES.map(|c| {
            let mut of = self.keywords.iter().zip(&quotes).filter(|(k, _)| k.1 == c);
            of.all(|(_, &q)| q)
        });
        (0..quotes.len())
            .filter(|&w| quotes[w] && !all[self.keywords[w].1 as usize])
            .collect()
    }

    fn group(&mut self, key: Key) -> usize {
        *self.ids.entry(key).or_insert_with(|| {
            self.groups.push(Group {
                key,
                slots: Vec::new(),
                words: HashSet::new(),
            });
            self.groups.len() - 1
        })
    }

    /// Gives the names and operators their words (module docs).
    fn share(&mut self) {
        let names = self.keywords.len() + 1;
        let categories = CATEGORIES.map(|c| {
            let of = (0..names - 1).filter(|&w| self.keywords[w].1 == c);
            of.collect::<Vec<WordId>>()
        });
        for s in 0..self.slots.len() {
            if self.slots[s].operator {
                continue;
            }
            for of in &categories {
                let have = &self.groups[self.slots[s].groups[0]].words;
                let lacks = of.iter().find(|&w| !have.contains(w));
                self.give(s, *lacks.unwrap_or(&of[s % of.len()]));
            }
        }
        let mut order: Vec<usize> = (0..self.groups.len()).collect();
        order.sort_by_key(|&g| self.groups[g].slots.len());
        for g in order {
            let words = match self.groups[g].key.operator {
                true => names..self.words.len(),
                false => 0..names,
            };
            for word in words {
                let group = &self.groups[g];
                if group.words.contains(&word) {
                    continue;
                }
                let whole = group.key.operator || group.key.state.is_none();
                let asks = |s: &&Slot| whole || s.odd.contains(&word);
                let slots = group.slots.iter().map(|&s| (s, &self.slots[s]));
                let least = slots.filter(|(_, s)| asks(s)).min_by_key(|(_, s)| {
                    let new = s.words.len() >= self.bases[s.base].1;
                    (new, s.words.len())
                });
                if let Some((s, _)) = least {
                    self.give(s, word);
                }
            }
        }
    }

    fn give(&mut self, s: usize, word: WordId) {
        let slot = &mut self.slots[s];
        slot.words.push(word);
        let times = &mut self.bases[slot.base].1;
        *times = slot.words.len().max(*times);
        for g in slot.groups {
            self.groups[g].words.insert(word);
        }
    }

    fn write(mut self) -> Spellings {
        let mut out = Spellings {
            bases: self.bases.iter().filter(|b| b.1 > 0).count(),
            ..Spellings::default()
        };
        for Group { key, slots, .. } in &self.groups {
            if key.state.is_none() && !slots.is_empty() {
                out.places[usize::from(key.operator)].insert((key.rule, key.position));
            }
        }
        let slots = std::mem::take(&mut self.slots);
        for slots in slots.chunk_by(|a, b| a.base == b.base) {
            let (base, times) = self.bases[slots[0].base].clone();
            for time in 0..times {
                let word = |s: &Slot| Some((s.at, *s.words.get(time)?));
                let words: Vec<(usize, WordId)> = slots.iter().filter_map(word).collect();
                let whole = self.spelled(&base, &words);
                if parses(&mut self.parser, &whole) {
                    out.sentences.push(whole);
                } else {
                    let alone = words.iter().map(|&word| self.spelled(&base, &[word]));
                    out.sentences.extend(alone);
                }
            }
        }
        dedup(&mut out.sentences);
        out
    }

    /// A statement with other words for some of its tokens.
    fn spelled(&self, source: &Source, words: &[(usize, WordId)]) -> Sentence {
        let mut source = source.clone();
        for &(at, word) in words {
            source.pieces[at].text = Some(self.words[word].clone());
        }
        source.sentence(self.g)
    }
}

/// The generation summary.
pub fn summarize(m: &Spellings, out: &mut String) {
    let _ = writeln!(
        out,
        "sentences (spellings): {} statements, which write {} others again; places of names: \
         {}, of operators: {}",
        m.sentences.len(),
        m.bases,
        m.places[0].len(),
        m.places[1].len()
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sentences::filtered_kinds;
    use crate::sentences::fixture::gram_y;
    use crate::sentences::source::fixture;

    /// The texts of the set made of `each` and `some`.
    fn texts(each: &[&str], some: &[&str]) -> HashSet<String> {
        let g = Generator::new(gram_y()).expect("a generator");
        let m = spell(&g, &fixture(each), &fixture(some)).expect("a set");
        let texts: HashSet<String> = m.sentences.iter().map(|s| s.sql.clone()).collect();
        assert_eq!(texts.len(), m.sentences.len(), "each text once");
        for s in &m.sentences {
            assert_eq!(
                s.tokens,
                filtered_kinds(&s.sql).expect("tokens"),
                "{}",
                s.sql
            );
        }
        texts
    }

    fn quoted_keywords() -> impl Iterator<Item = String> {
        keywords::all().iter().map(|k| format!("\"{}\"", k.name))
    }

    #[test]
    fn a_place_takes_every_word() {
        let texts = texts(&["drop table x", "alter role x rename to x"], &[]);
        for word in quoted_keywords().chain([NAME.to_owned()]) {
            assert!(texts.contains(&format!("drop table {word}")), "{word}");
            // An action refuses a role called `"none"` or `"public"`; the
            // words written with them have statements of their own.
            let first = format!("alter role {word} rename to ");
            assert!(texts.iter().any(|t| t.starts_with(&first)), "{word}");
            let second = format!(" rename to {word}");
            assert!(texts.iter().any(|t| t.ends_with(&second)), "{word}");
        }
        assert!(texts.contains("alter role \"none\" rename to x"));
    }

    #[test]
    fn a_state_takes_the_keywords_that_need_quotes_there() {
        let frames = [
            "select $1 over ( rows $1 preceding )",
            "select $1 over ( rows between $1 preceding and $1 preceding )",
        ];
        let calls = frames.map(|f| f.replace("select $1", "select x ( )"));
        let texts = texts(&calls.each_ref().map(String::as_str), &[]);
        // BETWEEN is no keyword that a column needs quotes for, but after
        // ROWS.
        for frame in [
            "rows \"between\" preceding",
            "rows \"between\" ( 1 ) preceding",
        ] {
            assert!(texts.iter().any(|t| t.contains(frame)), "{frame}");
        }
    }

    #[test]
    fn an_operator_place_takes_every_operator_in_each_state() {
        let texts = texts(&["select $1 [ $1 : $1 ]"], &[]);
        for operator in OPERATORS {
            for before in ["select", "[", ":"] {
                let text = format!("{before} {operator} $1 ");
                assert!(texts.iter().any(|t| t.contains(&text)), "{text}");
            }
        }
    }

    #[test]
    fn a_position_that_takes_names_and_operators_is_a_place_of_each() {
        let texts = texts(
            &[
                "create collation x ( x = || )",
                "create collation x ( x = x )",
            ],
            &[],
        );
        let after = |text: &String| text.split(" = ").last().map(str::to_owned);
        let values: HashSet<String> = texts.iter().filter_map(after).collect();
        for word in quoted_keywords().chain(OPERATORS.map(str::to_owned)) {
            assert!(values.contains(&format!("{word} )")), "{word}");
        }
    }

    #[test]
    fn a_place_has_a_share_of_statements() {
        let g = Generator::new(gram_y()).expect("a generator");
        let each = fixture(&["drop table x"]);
        let bases = |some: &[&str]| spell(&g, &each, &fixture(some)).expect("a set").bases;
        // A statement counts once.
        assert_eq!(bases(&["drop table x"; 20]), 1);
        // The first name of a list stands in a place of its own.
        let tables = |n: usize| format!("drop table x{}", " , x".repeat(n));
        let lists: Vec<String> = (1..20).map(tables).collect();
        let lists: Vec<&str> = lists.iter().map(String::as_str).collect();
        assert_eq!(bases(&lists), 1 + SHARE);
    }
}
