//! Keyword lookup: `ScanKeywordLookup` (src/common/kwlookup.c) over the
//! keyword list in `src/include/parser/kwlist.h`.
//!
//! PG 18 has 494 keywords: 330 unreserved, 63 col-name, 23 type-func-name,
//! 78 reserved; 455 may be bare column labels. PG 19 adds five unreserved
//! ones (499; 458 bare labels).
//!
//! The table and the hash function are generated
//! (`cargo xtask gen-keywords --pg 18` writes `generated/pg18/keywords.rs`,
//! and `--pg 19` `generated/pg19/keywords.rs`, one per major):
//! the hash is PostgreSQL's own, computed with the algorithm of
//! `src/tools/PerfectHash.pm`, so a lookup costs what C's does. A test below
//! checks it against the `kwlist_d.h` of the oracle's build tree.
//!
//! ## Algorithm (kwlookup.c L37-L84)
//!
//! 1. Reject `len > MAX_KEYWORD_LEN` (17 in PG 18, `current_timestamp`).
//! 2. Hash the word: for each byte `c = b | 0x20; a = a * 257 + c;
//!    b = b * 17 + c;` in uint32 arithmetic, then `h[a % 989] + h[b % 989]`
//!    (PG 18 values; PerfectHash.pm chooses them per keyword list).
//! 3. Reject `h < 0 || h >= num_keywords`.
//! 4. Compare with the candidate, folding only `A-Z` to `a-z`
//!    ("We must not use tolower() since it may produce the wrong translation
//!    in some locales (eg, Turkish)").
//!
//! Lookup runs on the raw identifier bytes **before** downcasing; a hit
//! returns the keyword's canonical spelling as the token value.
//!
//! Performance (docs/research/lexer_and_filter.md, Q3): the ported PG hash ran
//! at 17.3-17.9 ns per lookup and a generated 494-arm `match` at 18.2-18.5 ns;
//! `phf` (SipHash) took 31-33 ns. Keywords are about 40% of identifiers, so
//! this shows up end to end.

use pg_grammar_tables::TokenCode;

#[cfg(feature = "pg18")]
#[rustfmt::skip]
#[path = "generated/pg18/keywords.rs"]
mod generated;

#[cfg(all(feature = "pg19", not(feature = "pg18")))]
#[rustfmt::skip]
#[path = "generated/pg19/keywords.rs"]
mod generated;

use generated::{KEYWORDS, scan_keywords_hash_func};

/// Index into the keyword table (kwlist.h order, which is sorted).
pub type KeywordId = u16;

/// `UNRESERVED_KEYWORD` .. `RESERVED_KEYWORD` (src/include/common/keywords.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum KeywordCategory {
    Unreserved = 0,
    ColName = 1,
    TypeFuncName = 2,
    Reserved = 3,
}

/// One `PG_KEYWORD(name, token, category, label)` entry of kwlist.h.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keyword {
    /// Canonical lower-case spelling; also the token's string value.
    pub name: &'static str,
    /// Grammar token returned for it, e.g. `tok::ABORT_P`.
    pub token: TokenCode,
    pub category: KeywordCategory,
    /// `BARE_LABEL` (may be used as a column label without `AS`).
    pub bare_label: bool,
}

/// Longest keyword in bytes (`max_kw_len`; PG 18: 17).
pub const MAX_KEYWORD_LEN: usize = generated::MAX_KEYWORD_LEN;

/// `ScanKeywordLookup` (kwlookup.c L37-L84): the keyword `word` spells, if
/// any, ignoring ASCII case.
pub fn lookup(word: &[u8]) -> Option<KeywordId> {
    lookup_entry(word).map(|(id, _)| id)
}

/// [`lookup`], with the keyword's entry, so that the lexer never indexes
/// the table with an id.
pub(crate) fn lookup_entry(word: &[u8]) -> Option<(KeywordId, &'static Keyword)> {
    // L48-L50: too long to be any keyword.
    if word.len() > MAX_KEYWORD_LEN {
        return None;
    }
    // L57-L61: an out-of-range hash means no match.
    let h = scan_keywords_hash_func(word);
    let kw = usize::try_from(h).ok().and_then(|i| KEYWORDS.get(i))?;
    // L68-L81: fold only A-Z. Keywords contain no upper-case letter
    // (gen-keywords checks), so folding both sides, as
    // `eq_ignore_ascii_case` does, is the same comparison.
    if word.eq_ignore_ascii_case(kw.name.as_bytes()) {
        KeywordId::try_from(h).ok().map(|id| (id, kw))
    } else {
        None
    }
}

/// The keyword with index `id`.
///
/// # Panics
///
/// If `id` is not an index into [`all`]. Every `KeywordId` the lexer
/// produces comes from [`lookup`], so this happens only to a token built
/// by hand. The lexer itself does not call it.
#[allow(
    clippy::indexing_slicing,
    reason = "documented: an id that lookup() did not give is the caller's bug, \
              as an index past a slice is"
)]
pub fn keyword(id: KeywordId) -> &'static Keyword {
    &KEYWORDS[usize::from(id)]
}

/// All keywords in kwlist.h order.
pub fn all() -> &'static [Keyword] {
    &KEYWORDS
}

#[cfg(test)]
mod tests {
    use super::*;
    use pg_grammar_tables::active::tok;

    /// Keywords, unreserved, col-name, type-func-name, reserved and bare
    /// labels in kwlist.h, one row per major. PG 19 adds five unreserved
    /// keywords (`ignore` and `respect` AS_LABEL, `lsn`, `repack`, `wait`).
    #[cfg(feature = "pg18")]
    const COUNTS: [usize; 6] = [494, 330, 63, 23, 78, 455];
    #[cfg(feature = "pg19")]
    const COUNTS: [usize; 6] = [499, 335, 63, 23, 78, 458];

    #[test]
    fn counts_by_category_and_label() {
        let count = |c: KeywordCategory| all().iter().filter(|k| k.category == c).count();
        let counts = [
            all().len(),
            count(KeywordCategory::Unreserved),
            count(KeywordCategory::ColName),
            count(KeywordCategory::TypeFuncName),
            count(KeywordCategory::Reserved),
            all().iter().filter(|k| k.bare_label).count(),
        ];
        assert_eq!(counts, COUNTS);
        assert_eq!(
            all().iter().map(|k| k.name.len()).max(),
            Some(MAX_KEYWORD_LEN)
        );
    }

    #[test]
    fn every_keyword_is_found_in_any_ascii_case() {
        for (i, kw) in all().iter().enumerate() {
            let id = Some(i as KeywordId);
            assert_eq!(lookup(kw.name.as_bytes()), id, "{}", kw.name);
            assert_eq!(
                lookup(kw.name.to_ascii_uppercase().as_bytes()),
                id,
                "{}",
                kw.name
            );
            let mixed: Vec<u8> = kw
                .name
                .bytes()
                .enumerate()
                .map(|(j, b)| {
                    if j % 2 == 0 {
                        b.to_ascii_uppercase()
                    } else {
                        b
                    }
                })
                .collect();
            assert_eq!(lookup(&mixed), id, "{}", kw.name);
            assert_eq!(keyword(i as KeywordId), kw);
        }
    }

    #[test]
    fn tokens_categories_and_labels() {
        let get = |w: &str| keyword(lookup(w.as_bytes()).unwrap());
        // kwlist.h: PG_KEYWORD("select", SELECT, RESERVED_KEYWORD, BARE_LABEL)
        assert_eq!(
            *get("select"),
            Keyword {
                name: "select",
                token: tok::SELECT,
                category: KeywordCategory::Reserved,
                bare_label: true,
            }
        );
        // PG_KEYWORD("abort", ABORT_P, UNRESERVED_KEYWORD, BARE_LABEL)
        assert_eq!(get("ABORT").token, tok::ABORT_P);
        // PG_KEYWORD("year", YEAR_P, UNRESERVED_KEYWORD, AS_LABEL)
        assert!(!get("year").bare_label);
        // PG_KEYWORD("between", BETWEEN, COL_NAME_KEYWORD, BARE_LABEL)
        assert_eq!(get("between").category, KeywordCategory::ColName);
        // PG_KEYWORD("authorization", AUTHORIZATION, TYPE_FUNC_NAME_KEYWORD, BARE_LABEL)
        assert_eq!(get("authorization").category, KeywordCategory::TypeFuncName);
        // The longest: PG_KEYWORD("current_timestamp", ...)
        assert_eq!(get("CURRENT_TIMESTAMP").name.len(), 17);
    }

    #[test]
    fn non_keywords() {
        for word in [
            &b""[..],
            b"selec",
            b"selectx",
            b"xselect",
            b"current_timestampx",
            // `| 0x20` maps '@' onto '`' and '_' onto DEL; the comparison,
            // which folds only A-Z, still rejects such words.
            b"@bort",
            b"current\x7ftimestamp",
            b"CURRENT\x7fTIMESTAMP",
            // Only ASCII folds: a Turkish dotted capital I is not "i".
            "\u{130}N".as_bytes(),
            "\u{131}n".as_bytes(),
            b"in\xff",
            b"a",
            b"x",
        ] {
            assert_eq!(lookup(word), None, "{:?}", String::from_utf8_lossy(word));
        }
        // Keywords of one and two letters do exist.
        assert!(lookup(b"AS").is_some());
        assert!(lookup(b"In").is_some());
    }

    /// The generated hash equals the one PostgreSQL's build generated with
    /// gen_keywordlist.pl: `src/common/kwlist_d.h` in the oracle's build
    /// tree (`crates/pg-oracle/scripts/build-pg.sh`). Without that tree the
    /// test prints a note and passes, unless `TURSO_PG_PARSER_REQUIRE_ORACLE`
    /// is set, as in CI's oracle job; `cargo test -p pg-oracle --features
    /// oracle` builds it.
    #[test]
    fn generated_hash_equals_kwlist_d_h() {
        let Some(text) = read_kwlist_d_h() else {
            return;
        };
        let after = |anchor: &str| -> &str {
            let at = text
                .find(anchor)
                .unwrap_or_else(|| panic!("kwlist_d.h: no {anchor:?}"));
            &text[at + anchor.len()..]
        };
        let number = |s: &str| -> i64 {
            let end = s
                .find(|c: char| !(c.is_ascii_digit() || c == '-'))
                .unwrap_or(s.len());
            s[..end].parse().expect("a number")
        };

        // The names in index order: `ScanKeywords_kw_string` is
        // "abort\0" "absent\0" ... "zone" (gen_keywordlist.pl L122-L126).
        let body = after("ScanKeywords_kw_string[] =");
        let body = &body[..body.find(';').unwrap()];
        let names: Vec<&str> = body
            .split('"')
            .skip(1)
            .step_by(2)
            .map(|s| s.strip_suffix("\\0").unwrap_or(s))
            .collect();
        let ours: Vec<&str> = all().iter().map(|k| k.name).collect();
        assert_eq!(names, ours);
        assert_eq!(
            number(after("#define SCANKEYWORDS_NUM_KEYWORDS ")),
            ours.len() as i64
        );

        // `static const int16 h[989] = { ... };`
        let elem = after("static const int");
        let width: usize = elem[..elem.find(' ').unwrap()].parse().unwrap();
        assert_eq!(width, 8 * std::mem::size_of_val(&generated::HASH_TABLE[0]));
        let len = number(after(" h["));
        assert_eq!(len, generated::HASH_TABLE.len() as i64);
        let body = after(&format!(" h[{len}] = {{"));
        let h: Vec<i64> = body[..body.find('}').unwrap()]
            .split(',')
            .map(|v| v.trim().parse().unwrap())
            .collect();
        let ours: Vec<i64> = generated::HASH_TABLE
            .iter()
            .map(|&v| i64::from(v))
            .collect();
        assert_eq!(h, ours);

        assert_eq!(
            number(after("uint32\t\ta = ")),
            i64::from(generated::HASH_SEED1)
        );
        assert_eq!(
            number(after("uint32\t\tb = ")),
            i64::from(generated::HASH_SEED2)
        );
        assert!(text.contains("unsigned char c = *k++ | 0x20;"));
        assert_eq!(number(after("a = a * ")), i64::from(generated::HASH_MULT1));
        assert_eq!(number(after("b = b * ")), i64::from(generated::HASH_MULT2));
        assert!(text.contains(&format!("return h[a % {len}] + h[b % {len}];")));

        // The last member of `ScanKeywords` is max_kw_len.
        let list = after("const ScanKeywordList ScanKeywords = {");
        let list = &list[..list.find('}').unwrap()];
        let max_kw_len = list.split(',').next_back().unwrap().trim();
        assert_eq!(max_kw_len, MAX_KEYWORD_LEN.to_string());
    }

    /// `src/common/kwlist_d.h` of the oracle's build of the pinned commit,
    /// if it has been built.
    fn read_kwlist_d_h() -> Option<String> {
        use pg_grammar_tables::active::FEATURE;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let pins = std::fs::read_to_string(root.join("pins.tsv")).unwrap();
        let pin: Vec<&str> = pins
            .lines()
            .find(|l| l.starts_with(&format!("{FEATURE}\t")))
            .expect("pins.tsv has the build's major")
            .split('\t')
            .collect();
        // build-pg.sh L33: ${TURSO_PG_PARSER_CACHE:-$HOME/.cache/turso-pg-parser}
        let cache = match std::env::var_os("TURSO_PG_PARSER_CACHE") {
            Some(dir) => std::path::PathBuf::from(dir),
            None => {
                std::path::PathBuf::from(std::env::var_os("HOME")?).join(".cache/turso-pg-parser")
            }
        };
        let path = cache
            .join("postgres")
            .join(format!("{}-{}", pin[1], pin[2]))
            .join("src/common/kwlist_d.h");
        match std::fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(e) => {
                let why = format!(
                    "{}: {e}; not comparing the keyword hash with PostgreSQL's \
                     (`cargo test -p pg-oracle --features oracle` builds it)",
                    path.display()
                );
                assert!(
                    std::env::var_os("TURSO_PG_PARSER_REQUIRE_ORACLE").is_none(),
                    "{why}; TURSO_PG_PARSER_REQUIRE_ORACLE is set"
                );
                eprintln!("note: {why}");
                None
            }
        }
    }
}
