//! `--set walks`: statements that seeded walks of gram.y's tables write
//! (TODO.md item 6; [`crate::walk`] says what a walk is and how bytes
//! choose it).
//!
//! Walk `i` of seed `s` reads its bytes from SplitMix64 seeded with
//! `s + i * 2^32` (no two walks of a run share a stretch of the
//! generator's output):
//!
//! ```text
//! length   HEADER + 1 + below(CHOICES) bytes: 1 to CHOICES choices
//! byte 0   0, the default parse mode
//! 1..9     the swarm seed, the next draw
//! the rest one byte of each further draw
//! ```
//!
//! The set keeps the default parse mode because only there can the
//! oracle tell an error that an action raises from one that the tables
//! raise (its recognizer has no parse mode; the `validate` module), and an
//! action that rejects a name, `check_func_name` for example, raises
//! "syntax error" too. The `walk` fuzz target walks in every mode: it
//! compares `Parser::parse` with `raw_parser`, which needs no recognizer.
//!
//! A walk whose text an earlier walk of the run wrote is not kept. Each
//! kept walk is a statement that the tables accept, by construction;
//! `sentences --check` runs the steps it runs for the other sets, and
//! `check` compares `Parser::parse` with the oracle on each. Walk `i` of
//! seed `s` is `walk s:i` in the records, so `--seed s --count i+1`
//! writes it again.

use std::collections::HashSet;
use std::fmt::Write as _;

use super::automaton::Automaton;
use super::derive::Machine;
use super::generate::{Sentence, Target};
use super::render::Mode;
use crate::rng::Rng;
use crate::walk::{HEADER, Walker};

/// The seed `--seed` defaults to.
pub const SEED: u64 = 0;

/// The walks `--count` defaults to.
pub const COUNT: usize = 2048;

/// The most choice bytes a walk reads.
pub const CHOICES: usize = 128;

/// The walks, and how they were made.
#[derive(Default)]
pub struct Walks {
    pub sentences: Vec<Sentence>,
    pub seed: u64,
    pub count: usize,
    /// Walks whose text an earlier one wrote.
    pub repeated: usize,
    /// Over the kept walks: the tokens the bytes chose, those of the
    /// completions, and the chosen tokens the completions gave back.
    pub chosen: usize,
    pub completed: usize,
    pub dropped: usize,
    /// Kept walks that gave tokens back, and those that a completion
    /// through a kernel item ended rather than the cheapest one.
    pub backed_up: usize,
    pub not_cheapest: usize,
    /// Kept walks by the share of tokens their swarm leaves out: none, a
    /// quarter, half, three quarters.
    pub swarms: [usize; 4],
    /// The rules that the tables reduce in the kept walks.
    pub rules: usize,
}

/// The bytes of walk `index` of `seed` (module docs).
pub fn bytes(seed: u64, index: usize) -> Vec<u8> {
    let mut rng = Rng::new(seed.wrapping_add((index as u64) << 32));
    let len = HEADER + 1 + rng.below(CHOICES);
    let mut bytes = Vec::with_capacity(len);
    bytes.push(0);
    bytes.extend_from_slice(&rng.next_u64().to_le_bytes());
    while bytes.len() < len {
        bytes.push(rng.next_u64() as u8);
    }
    bytes
}

/// Walks `0..count` of `seed`, those whose text no earlier one wrote.
pub fn generate(walker: &Walker, seed: u64, count: usize) -> Result<Walks, String> {
    let a = walker.automaton();
    let mut m = Walks {
        seed,
        count,
        ..Walks::default()
    };
    let mut made = HashSet::new();
    let mut reduced = vec![false; usize::from(a.nrules()) + 1];
    for index in 0..count {
        let bytes = bytes(seed, index);
        let walk = walker
            .walk(&bytes)
            .map_err(|e| format!("sentences: walk {seed}:{index}: {e}"))?;
        if !made.insert(walk.sql.clone()) {
            m.repeated += 1;
            continue;
        }
        let mut replay = Machine::new(a);
        if !replay.run(&walk.tokens) {
            return Err(format!(
                "sentences: walk {seed}:{index}, {:?}, is a statement that the tables reject",
                walk.sql
            ));
        }
        for &rule in &replay.reductions {
            reduced[usize::from(rule)] = true;
        }
        m.chosen += walk.chosen;
        m.completed += walk.tokens.len() - walk.chosen;
        m.dropped += walk.dropped;
        m.backed_up += usize::from(walk.dropped > 0);
        m.not_cheapest += usize::from(!walk.cheapest);
        m.swarms[usize::from(walk.swarm)] += 1;
        m.sentences.push(Sentence {
            target: Target::Walk {
                seed,
                index: u32::try_from(index).map_err(|_| "sentences: too many walks")?,
            },
            tokens: walk.tokens,
            mode: Mode::Default,
            sql: walk.sql,
            accept: true,
            variant: None,
        });
    }
    m.rules = reduced.iter().skip(2).filter(|&&r| r).count();
    Ok(m)
}

/// The generation summary.
pub fn summarize(a: &Automaton, m: &Walks, out: &mut String) {
    let n = m.sentences.len().max(1);
    let _ = writeln!(
        out,
        "sentences (walks): {} statements of {} walks (with the text of an earlier one: \
         {}); seed {}, up to {CHOICES} choice bytes each",
        m.sentences.len(),
        m.count,
        m.repeated,
        m.seed
    );
    let _ = writeln!(
        out,
        "tokens per walk: {:.1} chosen, {:.1} written by the completion; walks that gave \
         chosen tokens back: {} ({} tokens); ended by a completion through a kernel item: \
         {}",
        m.chosen as f64 / n as f64,
        m.completed as f64 / n as f64,
        m.backed_up,
        m.dropped,
        m.not_cheapest
    );
    let _ = writeln!(
        out,
        "walks by the share of tokens their swarm leaves out: none {}, a quarter {}, half \
         {}, three quarters {}",
        m.swarms[0], m.swarms[1], m.swarms[2], m.swarms[3]
    );
    let _ = writeln!(
        out,
        "rules reduced (tables): {} of {}",
        m.rules,
        usize::from(a.nrules()) - 1
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_are_kept_once_and_come_back_from_their_seed() {
        let w = Walker::new().unwrap();
        let a = w.automaton();
        let m = generate(&w, 7, 40).unwrap();
        assert_eq!(m.sentences.len() + m.repeated, 40);
        let texts: HashSet<&str> = m.sentences.iter().map(|s| s.sql.as_str()).collect();
        assert_eq!(texts.len(), m.sentences.len());
        let sql = |m: &Walks| {
            m.sentences
                .iter()
                .map(|s| s.sql.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(sql(&m), sql(&generate(&w, 7, 40).unwrap()));
        // Walk i of a seed is the same in a longer run.
        let longer = generate(&w, 7, 60).unwrap();
        assert_eq!(sql(&m), sql(&longer)[..m.sentences.len()]);
        for s in &m.sentences {
            assert!(Machine::new(a).run(&s.tokens), "{}", s.sql);
            assert_eq!(s.mode, Mode::Default);
            let Target::Walk { seed, index } = s.target else {
                panic!("{:?}", s.target);
            };
            assert_eq!(w.walk(&bytes(seed, index as usize)).unwrap().sql, s.sql);
        }
        assert_eq!(m.swarms.iter().sum::<usize>(), m.sentences.len());
        assert!(m.rules > 100, "{}", m.rules);
    }

    #[test]
    fn the_bytes_of_a_walk() {
        let b = bytes(0, 0);
        assert!((HEADER + 1..=HEADER + CHOICES).contains(&b.len()));
        assert_eq!(b[0], 0);
        assert_ne!(bytes(0, 1), b);
        assert_ne!(bytes(1, 0), b);
        assert_eq!(bytes(0, 0), b);
    }
}
