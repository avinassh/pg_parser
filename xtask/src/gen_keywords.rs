//! `gen-keywords --pg 18` (milestone **M2**): the keyword table of
//! `src/include/parser/kwlist.h` and PostgreSQL's perfect hash for it.
//!
//! 1. Check that the vendored kwlist.h still matches its recorded SHA-256.
//! 2. Read its `PG_KEYWORD("name", TOKEN, CATEGORY, LABEL)` lines, as
//!    `gen_keywordlist.pl` does (L91-L118): only lines that start with
//!    `PG_KEYWORD("`, numbered 0..N-1 in file order, each name lower-case
//!    and the names in strictly ascending ASCII order.
//! 3. Check that every `TOKEN` is a token of the generated grammar
//!    (`crates/pg-grammar-tables/generated/<pg>/tokens.rs`), so the table
//!    can name codes as `tok::NAME` and hard-code no number.
//! 4. Compute the hash with [`generate_hash_function`], a port of
//!    `src/tools/PerfectHash.pm` (vendored), called as `gen_keywordlist.pl`
//!    L153-L154 calls it for `ScanKeywords`: case folding on.
//! 5. Write [`OUTPUTS`] into the output directory, which is a parameter so
//!    that `check-fresh` can generate into a temporary one.
//!
//! The result must equal the `kwlist_d.h` that PostgreSQL's build writes:
//! `generated_hash_equals_kwlist_d_h` in pg-lexer's `keywords.rs` compares
//! the checked-in file with the one in the oracle's build tree.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::pin::Pin;

/// The files `gen-keywords` writes. `README.md` beside them is hand-written.
pub const OUTPUTS: &[&str] = &["keywords.rs"];

/// `crates/pg-lexer/src/generated/<feature>`.
pub fn output_dir(root: &Path, feature: &str) -> PathBuf {
    root.join("crates/pg-lexer/src/generated").join(feature)
}

pub fn run(root: &Path, feature: &str) -> super::CmdResult {
    let pin = super::pin::load(root, feature)?;
    let out = output_dir(root, feature);
    let (keywords, hash) = generate(root, &pin, &out)?;
    println!(
        "gen-keywords: wrote {} for {} {}: {} keywords, longest {} bytes; \
         hash seeds {} and {}, multipliers {} and {}, table of {} {}",
        out.strip_prefix(root).unwrap_or(&out).display(),
        pin.feature,
        pin.tag,
        keywords.len(),
        max_len(&keywords),
        hash.seed1,
        hash.seed2,
        hash.mult1,
        hash.mult2,
        hash.table.len(),
        hash.elem.c_name(),
    );
    Ok(())
}

/// Read kwlist.h, compute the hash, and write [`OUTPUTS`] into `out`.
pub fn generate(root: &Path, pin: &Pin, out: &Path) -> Result<(Vec<Entry>, PerfectHash), String> {
    let kwlist_rel = "src/include/parser/kwlist.h";
    let kwlist = format!("vendor/postgres/{}/{kwlist_rel}", pin.feature);
    let text = std::fs::read(root.join(&kwlist)).map_err(|e| format!("reading {kwlist}: {e}"))?;
    if crate::sha256::hex(&text) != crate::vendored::sum_of(root, &pin.feature, kwlist_rel)? {
        return Err(format!(
            "{kwlist} differs from vendor/postgres/{}/SHA256SUMS; never edit vendored files \
             (run `cargo xtask vendor --pg {}`)",
            pin.feature,
            pin.feature.trim_start_matches("pg")
        ));
    }
    let text = String::from_utf8(text).map_err(|_| format!("{kwlist} is not UTF-8"))?;
    let keywords = parse_kwlist(&text).map_err(|e| format!("{kwlist}: {e}"))?;

    let tokens_rel = crate::gen_grammar::output_dir(root, &pin.feature).join("tokens.rs");
    let tokens = std::fs::read_to_string(&tokens_rel)
        .map_err(|e| format!("reading {}: {e}", tokens_rel.display()))?;
    let defined = token_names(&tokens);
    for kw in &keywords {
        if !defined.contains(&kw.token.as_str()) {
            return Err(format!(
                "{kwlist}: keyword {:?} has token {}, which the generated grammar does not \
                 define (run `cargo xtask gen-grammar --pg {}` first)",
                kw.name,
                kw.token,
                pin.feature.trim_start_matches("pg")
            ));
        }
    }

    let names: Vec<&[u8]> = keywords.iter().map(|k| k.name.as_bytes()).collect();
    let hash = generate_hash_function(&names, true)?;

    std::fs::create_dir_all(out).map_err(|e| format!("creating {}: {e}", out.display()))?;
    let path = out.join("keywords.rs");
    std::fs::write(&path, render(pin, &kwlist, &keywords, &hash))
        .map_err(|e| format!("writing {}: {e}", path.display()))?;
    Ok((keywords, hash))
}

/// One `PG_KEYWORD` line of kwlist.h.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// The grammar token, e.g. `ABORT_P`.
    pub token: String,
    /// The Rust `KeywordCategory` variant, e.g. `Unreserved`.
    pub category: &'static str,
    pub bare_label: bool,
}

/// Parse kwlist.h's `PG_KEYWORD("name", TOKEN, CATEGORY, LABEL)` lines with
/// the checks of `gen_keywordlist.pl` L91-L118.
fn parse_kwlist(text: &str) -> Result<Vec<Entry>, String> {
    let mut keywords: Vec<Entry> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        // gen_keywordlist.pl L94: /^PG_KEYWORD\("(\w+)"/
        let Some(rest) = line.strip_prefix("PG_KEYWORD(\"") else {
            continue;
        };
        let bad = |what: &str| format!("line {}: {what}: {line}", n + 1);
        let args = rest
            .split_once(')')
            .map(|(args, _)| args)
            .ok_or_else(|| bad("no closing parenthesis"))?;
        let fields: Vec<&str> = args.split(',').map(str::trim).collect();
        let [name, token, category, label] = fields[..] else {
            return Err(bad("expected four arguments"));
        };
        let name = name
            .strip_suffix('"')
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
            .ok_or_else(|| bad("the name is not a quoted word"))?;
        // gen_keywordlist.pl L101-L108: case folding needs lower-case keys.
        if name.bytes().any(|b| b.is_ascii_uppercase()) {
            return Err(bad("the keyword is not lower-case"));
        }
        if token.is_empty()
            || !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(bad("the token is not an identifier"));
        }
        let category = match category {
            "UNRESERVED_KEYWORD" => "Unreserved",
            "COL_NAME_KEYWORD" => "ColName",
            "TYPE_FUNC_NAME_KEYWORD" => "TypeFuncName",
            "RESERVED_KEYWORD" => "Reserved",
            _ => return Err(bad("unknown category")),
        };
        let bare_label = match label {
            "BARE_LABEL" => true,
            "AS_LABEL" => false,
            _ => return Err(bad("unknown label kind")),
        };
        // gen_keywordlist.pl L110-L118: strictly ascending ASCII order,
        // which also rejects duplicates.
        if let Some(prev) = keywords.last() {
            if prev.name.as_str() >= name {
                return Err(bad("the keyword is out of order"));
            }
        }
        keywords.push(Entry {
            name: name.to_owned(),
            token: token.to_owned(),
            category,
            bare_label,
        });
    }
    if keywords.is_empty() {
        return Err("no PG_KEYWORD lines".into());
    }
    Ok(keywords)
}

/// The names of `pub const NAME: u16 = N;` lines in a generated tokens.rs.
fn token_names(tokens_rs: &str) -> Vec<&str> {
    tokens_rs
        .lines()
        .filter_map(|l| l.strip_prefix("pub const "))
        .filter_map(|l| l.split_once(':').map(|(name, _)| name))
        .collect()
}

/// `max_len` of gen_keywordlist.pl L131-L143.
fn max_len(keywords: &[Entry]) -> usize {
    keywords.iter().map(|k| k.name.len()).max().unwrap_or(0)
}

/// The C type PerfectHash.pm picks for the mapping table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElemType {
    Int8,
    Int16,
    Int32,
}

impl ElemType {
    pub fn c_name(self) -> &'static str {
        match self {
            ElemType::Int8 => "int8",
            ElemType::Int16 => "int16",
            ElemType::Int32 => "int32",
        }
    }

    fn rust_name(self) -> &'static str {
        match self {
            ElemType::Int8 => "i8",
            ElemType::Int16 => "i16",
            ElemType::Int32 => "i32",
        }
    }
}

/// What `PerfectHash::generate_hash_function` puts into the C function it
/// returns: `a` starts at `seed1` and `b` at `seed2`; per key byte `c`
/// (OR 0x20 when case folding), `a = a * mult1 + c` and `b = b * mult2 + c`
/// in uint32 arithmetic; the result is `h[a % n] + h[b % n]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerfectHash {
    pub mult1: u32,
    pub mult2: u32,
    pub seed1: u32,
    pub seed2: u32,
    pub elem: ElemType,
    /// `h[]`, unused entries already set to the unused flag.
    pub table: Vec<i64>,
}

/// `generate_hash_function` (PerfectHash.pm L71-L154), without the C text:
/// try the parameters in the same order and keep the first that works.
pub fn generate_hash_function(keys: &[&[u8]], case_fold: bool) -> Result<PerfectHash, String> {
    // PerfectHash.pm L83: "The multipliers are chosen to be primes that are
    // cheap to calculate via shift-and-add".
    let mult1 = 257;
    for seed1 in 0..10 {
        for seed2 in 0..10 {
            for mult2 in [17, 31, 127, 8191] {
                if let Some((elem, table)) =
                    construct_hash_table(keys, mult1, mult2, seed1, seed2, case_fold)?
                {
                    return Ok(PerfectHash {
                        mult1,
                        mult2,
                        seed1,
                        seed2,
                        elem,
                        table,
                    });
                }
            }
        }
    }
    Err("failed to generate perfect hash".into())
}

/// `_calc_hash` (PerfectHash.pm L165-L177): the run-time hash, in uint32
/// arithmetic.
pub fn calc_hash(key: &[u8], mult: u32, seed: u32, case_fold: bool) -> u32 {
    let mut result = seed;
    for &c in key {
        let cn = if case_fold { c | 0x20 } else { c };
        // `($result * $mult + $cn) % 4294967296`
        result = result.wrapping_mul(mult).wrapping_add(u32::from(cn));
    }
    result
}

/// `_construct_hash_table` (PerfectHash.pm L188-L376). `Ok(None)` is the
/// Perl's empty list (try other parameters); `Err` is its `die`.
fn construct_hash_table(
    keys: &[&[u8]],
    mult1: u32,
    mult2: u32,
    seed1: u32,
    seed2: u32,
    case_fold: bool,
) -> Result<Option<(ElemType, Vec<i64>)>, String> {
    // One edge per key, one vertex per mapping-table entry: at least
    // 2 * K + 1 of them, and not a multiple of either multiplier.
    let nedges = keys.len();
    let mut nverts = 2 * nedges + 1;
    while nverts % mult1 as usize == 0 || nverts % mult2 as usize == 0 {
        nverts += 1;
    }

    let mut edges: Vec<(usize, usize)> = Vec::with_capacity(nedges);
    for key in keys {
        let left = calc_hash(key, mult1, seed1, case_fold) as usize % nverts;
        let right = calc_hash(key, mult2, seed2, case_fold) as usize % nverts;
        // An edge from a vertex to itself is a cycle.
        if left == right {
            return Ok(None);
        }
        edges.push((left, right));
    }

    // The Perl keeps each vertex's edges in a hash used as a set. Its key
    // order is unspecified, but it is read only when the set has exactly
    // one member, so a vector is an exact replacement.
    let mut vertex_edges: Vec<Vec<usize>> = vec![Vec::new(); nverts];
    for (e, &(left, right)) in edges.iter().enumerate() {
        vertex_edges[left].push(e);
        vertex_edges[right].push(e);
    }

    // Peel off edges at vertices of degree 1; the graph was acyclic iff
    // every edge goes. `unshift` puts each removed edge at the front.
    //
    //   startv = 0, 1, 2, ...:  while degree(v) == 1:
    //       e = v's edge; unlink e from both ends; unshift e; v = other end
    let mut output_order: std::collections::VecDeque<usize> =
        std::collections::VecDeque::with_capacity(nedges);
    for startv in 0..nverts {
        let mut v = startv;
        while vertex_edges[v].len() == 1 {
            let e = vertex_edges[v][0];
            vertex_edges[v].clear();
            let (left, right) = edges[e];
            let v2 = if left == v { right } else { left };
            vertex_edges[v2].retain(|&x| x != e);
            output_order.push_front(e);
            v = v2;
        }
    }
    if output_order.len() != nedges {
        return Ok(None);
    }

    // Assign entries in that order so that h[left] + h[right] == e for
    // every edge: each edge still has an unvisited end when it is reached.
    let mut hashtab = vec![0i64; nverts];
    let mut visited = vec![false; nverts];
    for &e in &output_order {
        let (l, r) = edges[e];
        if !visited[l] {
            hashtab[l] = e as i64 - hashtab[r];
        } else {
            if visited[r] {
                return Err("oops, doubly used hashtab entry".into());
            }
            hashtab[r] = e as i64 - hashtab[l];
        }
        visited[l] = true;
        visited[r] = true;
    }

    // The narrowest type that holds every value and an unused flag that
    // pushes any sum out of range (>= nedges).
    let mut hmin = nedges as i64;
    let mut hmax = 0;
    for &h in &hashtab {
        hmin = hmin.min(h);
        hmax = hmax.max(h);
    }
    let n = nedges as i64;
    let (elem, unused_flag) = if hmin >= -0x7F && hmax <= 0x7F && hmin + 0x7F >= n {
        (ElemType::Int8, 0x7F)
    } else if hmin >= -0x7FFF && hmax <= 0x7FFF && hmin + 0x7FFF >= n {
        (ElemType::Int16, 0x7FFF)
    } else if hmin >= -0x7FFF_FFFF && hmax <= 0x7FFF_FFFF && hmin + 0x3FFF_FFFF >= n {
        (ElemType::Int32, 0x3FFF_FFFF)
    } else {
        return Err("hash table values too wide".into());
    };
    for (h, &seen) in hashtab.iter_mut().zip(&visited) {
        if !seen {
            *h = unused_flag;
        }
    }
    Ok(Some((elem, hashtab)))
}

/// `generated/<pg>/keywords.rs`.
fn render(pin: &Pin, kwlist: &str, keywords: &[Entry], hash: &PerfectHash) -> String {
    let major = pin.feature.trim_start_matches("pg");
    let n = keywords.len();
    let nhash = hash.table.len();
    let mut s = format!(
        "// @generated by `cargo xtask gen-keywords --pg {major}`. Do not edit.\n\
         //\n\
         // Source: {kwlist} of PostgreSQL {tag}\n\
         // ({commit}). The hash is the one that\n\
         // src/tools/PerfectHash.pm computes when src/tools/gen_keywordlist.pl\n\
         // builds ScanKeywords (kwlist_d.h) from that file.\n\
         \n\
         use pg_grammar_tables::{feature}::tok;\n\
         \n\
         use crate::keywords::Keyword;\n\
         use crate::keywords::KeywordCategory::{{ColName, Reserved, TypeFuncName, Unreserved}};\n\
         \n\
         /// `SCANKEYWORDS_NUM_KEYWORDS`.\n\
         pub const NUM_KEYWORDS: usize = {n};\n\
         \n\
         /// `max_kw_len`: the longest keyword, in bytes.\n\
         pub const MAX_KEYWORD_LEN: usize = {max};\n\
         \n\
         /// kwlist.h in file order; a keyword's index is its `KeywordId`.\n\
         pub static KEYWORDS: [Keyword; NUM_KEYWORDS] = [\n",
        tag = pin.tag,
        commit = pin.commit,
        feature = pin.feature,
        max = max_len(keywords),
    );
    for kw in keywords {
        writeln!(
            s,
            "    Keyword {{ name: {:?}, token: tok::{}, category: {}, bare_label: {} }},",
            kw.name, kw.token, kw.category, kw.bare_label
        )
        .unwrap();
    }
    write!(
        s,
        "];\n\
         \n\
         /// `h[]` of `ScanKeywords_hash_func`; unused entries hold {unused}.\n\
         pub static HASH_TABLE: [{elem}; {nhash}] = [\n",
        unused = match hash.elem {
            ElemType::Int8 => "0x7F",
            ElemType::Int16 => "0x7FFF",
            ElemType::Int32 => "0x3FFFFFFF",
        },
        elem = hash.elem.rust_name(),
    )
    .unwrap();
    // Eight to a line, as PerfectHash.pm L120-L130 lays out the C.
    for row in hash.table.chunks(8) {
        s.push_str("   ");
        for v in row {
            write!(s, " {v},").unwrap();
        }
        s.push('\n');
    }
    write!(
        s,
        "];\n\
         \n\
         /// Initial value of `a`.\n\
         pub const HASH_SEED1: u32 = {seed1};\n\
         /// Initial value of `b`.\n\
         pub const HASH_SEED2: u32 = {seed2};\n\
         /// Multiplier of `a`.\n\
         pub const HASH_MULT1: u32 = {mult1};\n\
         /// Multiplier of `b`.\n\
         pub const HASH_MULT2: u32 = {mult2};\n\
         \n\
         /// `ScanKeywords_hash_func`: the keyword index if `key` is a keyword,\n\
         /// else some value that may be in range, so the caller compares.\n\
         pub fn scan_keywords_hash_func(key: &[u8]) -> i32 {{\n\
         \x20   let mut a: u32 = HASH_SEED1;\n\
         \x20   let mut b: u32 = HASH_SEED2;\n\
         \x20   for &k in key {{\n\
         \x20       let c = u32::from(k | 0x20);\n\
         \x20       a = a.wrapping_mul(HASH_MULT1).wrapping_add(c);\n\
         \x20       b = b.wrapping_mul(HASH_MULT2).wrapping_add(c);\n\
         \x20   }}\n\
         \x20   // `% {nhash}` keeps both indexes inside the table, so the fallback is\n\
         \x20   // never taken and the compiler drops the checks.\n\
         \x20   let at = |h: u32| HASH_TABLE.get((h % {nhash}) as usize).map_or(0, |&v| i32::from(v));\n\
         \x20   at(a) + at(b)\n\
         }}\n",
        seed1 = hash.seed1,
        seed2 = hash.seed2,
        mult1 = hash.mult1,
        mult2 = hash.mult2,
    )
    .unwrap();
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The defining property: every key hashes to its own index.
    fn check_perfect(keys: &[&[u8]]) -> PerfectHash {
        let hash = generate_hash_function(keys, true).unwrap();
        let n = hash.table.len() as u32;
        for (i, key) in keys.iter().enumerate() {
            let a = calc_hash(key, hash.mult1, hash.seed1, true) % n;
            let b = calc_hash(key, hash.mult2, hash.seed2, true) % n;
            assert_eq!(
                hash.table[a as usize] + hash.table[b as usize],
                i as i64,
                "{:?}",
                String::from_utf8_lossy(key)
            );
        }
        hash
    }

    #[test]
    fn small_key_sets_hash_perfectly() {
        let hash = check_perfect(&[b"abort", b"select", b"zone"]);
        // 2 * 3 + 1 = 7 entries. Three edges without a cycle touch four to
        // six of them; the others hold int8's unused flag.
        assert_eq!(hash.table.len(), 7);
        assert_eq!(hash.elem, ElemType::Int8);
        let unused = hash.table.iter().filter(|&&h| h == 0x7F).count();
        assert!((1..=3).contains(&unused), "{:?}", hash.table);
        // One key of one byte: with seed2 = 0 both hashes of "a" are
        // 97 % 3, so only a later seed works.
        assert_eq!(check_perfect(&[b"a"]).seed2, 1);
    }

    #[test]
    fn case_folding_ors_0x20() {
        assert_eq!(
            calc_hash(b"SeLeCt", 257, 0, true),
            calc_hash(b"select", 257, 0, true)
        );
        assert_ne!(
            calc_hash(b"SELECT", 257, 0, false),
            calc_hash(b"select", 257, 0, false)
        );
        // uint32 wrap-around: 17 bytes of 'z' overflow many times.
        let mut expected: u64 = 0;
        for _ in 0..17 {
            expected = (expected * 257 + u64::from(b'z')) % (1 << 32);
        }
        assert_eq!(u64::from(calc_hash(&[b'z'; 17], 257, 0, true)), expected);
    }

    #[test]
    fn kwlist_checks() {
        let ok = "PG_KEYWORD(\"abort\", ABORT_P, UNRESERVED_KEYWORD, BARE_LABEL)\n\
                  /* PG_KEYWORD(\"ignored\", X, RESERVED_KEYWORD, AS_LABEL) */\n\
                  PG_KEYWORD(\"analyse\", ANALYSE, RESERVED_KEYWORD, AS_LABEL)\t\t/* British */\n";
        let kws = parse_kwlist(ok).unwrap();
        assert_eq!(
            kws[1],
            Entry {
                name: "analyse".into(),
                token: "ANALYSE".into(),
                category: "Reserved",
                bare_label: false,
            }
        );
        assert_eq!(kws.len(), 2);
        for bad in [
            "PG_KEYWORD(\"b\", B, RESERVED_KEYWORD, AS_LABEL)\n\
             PG_KEYWORD(\"a\", A, RESERVED_KEYWORD, AS_LABEL)\n",
            "PG_KEYWORD(\"a\", A, RESERVED_KEYWORD, AS_LABEL)\n\
             PG_KEYWORD(\"a\", A, RESERVED_KEYWORD, AS_LABEL)\n",
            "PG_KEYWORD(\"Abc\", A, RESERVED_KEYWORD, AS_LABEL)\n",
            "PG_KEYWORD(\"a\", A, NO_KEYWORD, AS_LABEL)\n",
            "PG_KEYWORD(\"a\", A, RESERVED_KEYWORD)\n",
            "",
        ] {
            assert!(parse_kwlist(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn token_names_of_tokens_rs() {
        let text = "// header\n#![allow(non_upper_case_globals)]\n\
                    pub const YYEOF: u16 = 0;\npub const ABORT_P: u16 = 275;\n";
        assert_eq!(token_names(text), ["YYEOF", "ABORT_P"]);
    }
}
