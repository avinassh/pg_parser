//! `pg-difftest fuzz-seeds`: the inputs from which the fuzz targets'
//! seeds, `fuzz/seeds/<target>/`, are minimized (TODO.md item 25,
//! decision D109).
//!
//! ```text
//! pg-difftest fuzz-seeds --out DIR
//! ```
//!
//! It writes each input of the golden files, of the regression corpus and
//! of the eight sets of sentences of the build's major
//! ([`inputs::SENTENCES`], those that are not for the deparser alone),
//! twice: as the `lex`
//! target reads an input, in `DIR/lex/`, and as the `parse` and `diff`
//! targets read one, in `DIR/parse/`. The first byte is 0, for the
//! default settings and parse mode, unless the input has settings or a
//! mode of its own ([`super::flags`]); the `lex` target reads no mode. Each
//! file is named by the SHA-1 of its bytes, as libFuzzer names the files
//! of a corpus, so an input that is already in the directory, from another
//! set or from the other major's run, is written once.
//!
//! An input of more than [`MAX_LEN`] bytes is left out. Without
//! `-max_len`, libFuzzer limits a run's inputs to the longest input of its
//! corpus, or to 4,096 bytes if that is more, and the `diff` target, whose
//! mutator turns libFuzzer's `-len_control` off, makes inputs that long
//! from the start: a seed of 100 KB would make every run's inputs longer,
//! and slower, than the runs before the seeds. The deep statements that
//! this leaves out, the stack limits of the `depth` sentences, have
//! `check`'s and `stack`'s runs.
//!
//! `scripts/fuzz-seeds.sh` runs it for both majors into one directory,
//! then minimizes the inputs per target with `cargo fuzz cmin`, for
//! PostgreSQL 18, and adds those that give 19's build more coverage. The
//! `walk` target reads choices, not text, so its seeds are the
//! minimized corpus of one of its own runs (decision D93); the `cost` and
//! `deparse` targets read the `diff` target's inputs and start from its
//! seeds (decisions D97 and D118).

use std::path::Path;
use std::time::Instant;

use pg_parser::RawParseMode;

use crate::check::inputs::{self, SENTENCES, Selection};
use crate::check::{lex_config, path_arg};
use crate::hash::{Sha1, hex};

/// The longest input written, first byte included: libFuzzer's default
/// `-max_len`.
pub(crate) const MAX_LEN: usize = 4096;

const USAGE: &str = "usage: pg-difftest fuzz-seeds --out DIR";

/// What one set gave.
#[derive(Default)]
struct Count {
    inputs: usize,
    long: usize,
    lex: usize,
    parse: usize,
}

pub(crate) fn run(args: &[String]) -> crate::CmdResult {
    let mut out = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out" => out = Some(path_arg(&mut args, arg)?),
            other => return Err(format!("fuzz-seeds: unknown argument {other:?}\n{USAGE}")),
        }
    }
    let out = out.ok_or_else(|| format!("fuzz-seeds needs --out DIR\n{USAGE}"))?;
    let started = Instant::now();
    let selection = Selection {
        golden: true,
        corpus: true,
        sentences: SENTENCES.to_vec(),
        ..Selection::default()
    };
    let read = inputs::read(&selection, None)?;
    let (lex_dir, parse_dir) = (out.join("lex"), out.join("parse"));
    for dir in [&lex_dir, &parse_dir] {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut counts: Vec<(&str, Count)> = Vec::new();
    for input in &read.list {
        if counts.last().is_none_or(|(set, _)| *set != input.set) {
            counts.push((input.set, Count::default()));
        }
        let Some((_, count)) = counts.last_mut() else {
            continue;
        };
        count.inputs += 1;
        let sql = input.sql.as_bytes();
        if 1 + sql.len() > MAX_LEN {
            count.long += 1;
            continue;
        }
        let config = lex_config(input.gucs);
        let lex = super::flags(config, RawParseMode::Default);
        let parse = super::flags(config, input.mode.parse_mode());
        count.lex += usize::from(write(&lex_dir, lex, sql)?);
        count.parse += usize::from(write(&parse_dir, parse, sql)?);
    }
    println!(
        "fuzz-seeds: {} inputs of PostgreSQL {} in {:.1} s, to {}",
        read.list.len(),
        pg_grammar_tables::active::FEATURE,
        started.elapsed().as_secs_f64(),
        out.display()
    );
    println!(
        "{:<22} {:>8} {:>9} {:>9} {:>9}",
        "set", "inputs", "too long", "new lex", "new parse"
    );
    let mut total = Count::default();
    for (set, count) in &counts {
        println!(
            "{set:<22} {:>8} {:>9} {:>9} {:>9}",
            count.inputs, count.long, count.lex, count.parse
        );
        total.inputs += count.inputs;
        total.long += count.long;
        total.lex += count.lex;
        total.parse += count.parse;
    }
    println!(
        "{:<22} {:>8} {:>9} {:>9} {:>9}",
        "all", total.inputs, total.long, total.lex, total.parse
    );
    Ok(())
}

/// Write `first` and `sql` to a file of `dir` named by their SHA-1, unless
/// it is there already; whether it was written.
fn write(dir: &Path, first: u8, sql: &[u8]) -> Result<bool, String> {
    let mut bytes = Vec::with_capacity(1 + sql.len());
    bytes.push(first);
    bytes.extend_from_slice(sql);
    let mut sha1 = Sha1::new();
    sha1.update(&bytes);
    let path = dir.join(hex(&sha1.finish()));
    if path.exists() {
        return Ok(false);
    }
    std::fs::write(&path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_input_is_written_once_under_its_sha1() {
        let dir = std::env::temp_dir().join(format!("fuzz-seeds-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temporary directory");
        assert_eq!(write(&dir, 0, b"SELECT 1"), Ok(true));
        assert_eq!(write(&dir, 0, b"SELECT 1"), Ok(false));
        assert_eq!(write(&dir, 0x30, b"int"), Ok(true));
        // `printf '\0SELECT 1' | sha1sum`
        let bytes = std::fs::read(dir.join("10144f3578f2a0007b52d179031b580f52db242f"));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(bytes.ok().as_deref(), Some(&b"\0SELECT 1"[..]));
    }
}
