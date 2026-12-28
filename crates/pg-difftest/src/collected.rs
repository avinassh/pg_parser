//! The inputs that PostgreSQL's own tests give `raw_parser` (TODO.md item
//! 2, decision D95), or the test suites of its clients (decision D100):
//! `check`, `deparse` and `server-check` read them with `--collected DIR`.
//!
//! `crates/pg-oracle/scripts/collect-pg.sh` builds a copy of the oracle's
//! tree whose `raw_parser` first writes its input down
//! (`crates/pg-oracle/scripts/collect.patch`), runs PostgreSQL's test
//! suites, a pg_dump and its restore through it, and leaves a directory:
//!
//! ```text
//! collected/
//!   info             tag: REL_18_7, commit: ..., how each step ended
//!   raw/<pid>.raw    every input of raw_parser in process <pid>, in order
//!   raw/<pid>-1.raw  the same for a later process with the same pid, ...
//! ```
//!
//! A `.raw` file is one process's list of records, each a header line of
//! tab-separated fields, then the input's bytes and a newline:
//!
//! ```text
//! T1  mode  standard_conforming_strings  backslash_quote  escape_string_warning
//!     encoding  backend type  application_name  length
//! ```
//!
//! `mode` is the `RawParseMode` (0 to 5), the settings are the scanner's
//! (`backslash_quote` 0 off, 1 on, 2 safe_encoding), `encoding` is the
//! database's, and the backend type and `application_name` say where the
//! input came from: pg_regress names each test (`pg_regress/plpgsql`),
//! and initdb's standalone backend has none.
//!
//! `crates/pg-oracle/scripts/clients-pg.sh` leaves a directory of the
//! same form, of what the test suites of client drivers and ORMs send a
//! server of another such copy, each suite's inputs labelled with its
//! name (`clients/django`; decision D100).
//!
//! [`read`] keeps each distinct input once: its text, parse mode and
//! settings, with where it was first seen (the least such label, so that
//! the order in which processes ran does not matter) and how often it was
//! parsed. It keeps only inputs in UTF8 databases, the one encoding the
//! oracle reads, and counts the others. The collection has to be of the
//! build's pin, which `info` names: another major's settings and modes
//! need not be this one's.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use pg_oracle::{BackslashQuote, Gucs};

use crate::paths;
use crate::sentences::Mode;

/// One distinct input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Collected {
    pub sql: String,
    pub mode: Mode,
    pub gucs: Gucs,
    /// Where it was first seen: the `application_name` and the backend
    /// type (`pg_regress/plpgsql (client backend)`), or the type alone.
    pub label: String,
    /// How many times the tests parsed it.
    pub count: usize,
}

/// A collection, read.
#[derive(Debug, Default)]
pub struct Collection {
    /// The distinct inputs, by parse mode, then text, then settings.
    pub inputs: Vec<Collected>,
    /// How many distinct inputs there are, which [`Collection::summary`]
    /// says after `inputs` is taken.
    pub distinct: usize,
    /// How many of them are in the default parse mode.
    pub in_default_mode: usize,
    /// The `.raw` files, one per process that parsed something: the
    /// patch never opens one that another process wrote.
    pub files: usize,
    /// Every record of every file.
    pub records: usize,
    /// The records left out because their database's encoding is not
    /// UTF8, by encoding.
    pub other_encodings: BTreeMap<String, usize>,
    /// The records of a UTF8 database whose text is not UTF-8, left out.
    pub not_utf8: usize,
    /// The last records of files that end inside one, as when a process
    /// dies while it writes: left out. A record cut short anywhere else
    /// is an error, since each file has one writer.
    pub cut: usize,
}

impl Collection {
    /// One line about the collection, for the commands that read one.
    pub fn summary(&self) -> String {
        let mut left = Vec::new();
        for (encoding, n) in &self.other_encodings {
            left.push(format!("{n} in {encoding} databases"));
        }
        if self.not_utf8 > 0 {
            left.push(format!("{} not UTF-8", self.not_utf8));
        }
        if self.cut > 0 {
            left.push(format!("{} cut short", self.cut));
        }
        format!(
            "collected: {} records from {} processes, {} distinct inputs, {} of them in the \
             default parse mode{}",
            self.records,
            self.files,
            self.distinct,
            self.in_default_mode,
            if left.is_empty() {
                String::new()
            } else {
                format!("; left out: {}", left.join(", "))
            }
        )
    }
}

/// Reads the collection in `dir`, which `collect-pg.sh` printed, for the
/// build's pin.
pub fn read(dir: &Path) -> Result<Collection, String> {
    let (_, tag, commit) = paths::pin()?;
    let info_path = dir.join("info");
    let info = std::fs::read_to_string(&info_path).map_err(|e| {
        format!(
            "{}: {e} (collect-pg.sh writes it last, when the collection is complete)",
            info_path.display()
        )
    })?;
    let field = |name: &str| {
        info.lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix(": "))
            .unwrap_or("")
    };
    if field("tag") != tag || field("commit") != commit {
        return Err(format!(
            "{} is a collection of {} ({}), not of this build's pin, {tag} ({commit}): \
             run crates/pg-oracle/scripts/collect-pg.sh {tag} {commit}",
            dir.display(),
            field("tag"),
            field("commit"),
        ));
    }
    let raw = dir.join("raw");
    let mut names: Vec<_> = std::fs::read_dir(&raw)
        .map_err(|e| format!("{}: {e}", raw.display()))?
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension()? == "raw").then_some(path)
        })
        .collect();
    names.sort();
    let mut seen = Seen::default();
    for path in &names {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        seen.file(&bytes)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    seen.collection.files = names.len();
    Ok(seen.finish())
}

/// What makes two records the same input: the text, the parse mode and
/// the three settings (`backslash_quote` as its number).
type Key = (String, Mode, bool, u8, bool);

/// A distinct input's settings, least label and count so far.
struct Entry {
    gucs: Gucs,
    label: String,
    count: usize,
}

/// The records read so far.
#[derive(Default)]
struct Seen {
    distinct: HashMap<Key, Entry>,
    collection: Collection,
}

impl Seen {
    /// Reads one `.raw` file's records.
    fn file(&mut self, bytes: &[u8]) -> Result<(), String> {
        let mut at = 0;
        while at < bytes.len() {
            let rest = bytes.get(at..).unwrap_or_default();
            let Some(newline) = rest.iter().position(|&b| b == b'\n') else {
                // A header without its newline: the process died in it.
                self.collection.cut += 1;
                return Ok(());
            };
            let line = std::str::from_utf8(rest.get(..newline).unwrap_or_default())
                .map_err(|_| format!("byte {at}: a header that is not UTF-8"))?;
            let header = header(line).map_err(|e| format!("byte {at}: {e}: {line:?}"))?;
            let text = rest
                .get(newline + 1..)
                .and_then(|r| r.get(..header.len.checked_add(1)?));
            let Some(text) = text else {
                self.collection.cut += 1;
                return Ok(());
            };
            let (text, end) = text.split_at(header.len);
            if end != b"\n" {
                return Err(format!(
                    "byte {at}: {} bytes of input without the newline after them",
                    header.len
                ));
            }
            self.record(&header, text)?;
            at += newline + 1 + header.len + 1;
        }
        Ok(())
    }

    fn record(&mut self, header: &Header<'_>, text: &[u8]) -> Result<(), String> {
        self.collection.records += 1;
        if header.encoding != "UTF8" {
            *self
                .collection
                .other_encodings
                .entry(header.encoding.to_owned())
                .or_default() += 1;
            return Ok(());
        }
        let Ok(sql) = std::str::from_utf8(text) else {
            self.collection.not_utf8 += 1;
            return Ok(());
        };
        // PostgreSQL 19's server has neither setting, and its oracle
        // aborts on either off (decision D70): such a record is not of
        // this pin.
        if cfg!(not(feature = "pg18")) && !(header.scs && header.esw) {
            return Err("standard_conforming_strings or escape_string_warning off, \
                        which no PostgreSQL 19 session can have"
                .into());
        }
        let label = if header.app.is_empty() {
            header.kind.to_owned()
        } else {
            format!("{} ({})", header.app, header.kind)
        };
        let key = (
            sql.to_owned(),
            header.mode,
            header.scs,
            header.bq as u8,
            header.esw,
        );
        let entry = self.distinct.entry(key).or_insert_with(|| Entry {
            gucs: Gucs {
                standard_conforming_strings: header.scs,
                backslash_quote: header.bq,
                escape_string_warning: header.esw,
            },
            label: label.clone(),
            count: 0,
        });
        if label < entry.label {
            entry.label = label;
        }
        entry.count += 1;
        Ok(())
    }

    fn finish(mut self) -> Collection {
        let mut inputs: Vec<Collected> = self
            .distinct
            .into_iter()
            .map(|((sql, mode, ..), entry)| Collected {
                sql,
                mode,
                gucs: entry.gucs,
                label: entry.label,
                count: entry.count,
            })
            .collect();
        let settings = |g: &Gucs| {
            (
                g.standard_conforming_strings,
                g.backslash_quote as u8,
                g.escape_string_warning,
            )
        };
        inputs.sort_by(|a, b| {
            (a.mode, &a.sql, settings(&a.gucs)).cmp(&(b.mode, &b.sql, settings(&b.gucs)))
        });
        self.collection.distinct = inputs.len();
        self.collection.in_default_mode = inputs.iter().filter(|i| i.mode == Mode::Default).count();
        self.collection.inputs = inputs;
        self.collection
    }
}

/// A record's header line, without its newline.
#[derive(Debug, PartialEq)]
struct Header<'a> {
    mode: Mode,
    scs: bool,
    bq: BackslashQuote,
    esw: bool,
    encoding: &'a str,
    kind: &'a str,
    app: &'a str,
    len: usize,
}

fn header(line: &str) -> Result<Header<'_>, String> {
    let fields: Vec<&str> = line.split('\t').collect();
    let [format, mode, scs, bq, esw, encoding, kind, app, len] = fields[..] else {
        return Err(format!("{} fields, not 9", fields.len()));
    };
    if format != "T1" {
        return Err(format!("format {format:?}, not T1"));
    }
    let flag = |name: &str, value: &str| match value {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err(format!("{name} {value:?}, not 0 or 1")),
    };
    Ok(Header {
        mode: match mode {
            "0" => Mode::Default,
            "1" => Mode::TypeName,
            "2" => Mode::PlpgsqlExpr,
            "3" => Mode::PlpgsqlAssign1,
            "4" => Mode::PlpgsqlAssign2,
            "5" => Mode::PlpgsqlAssign3,
            _ => return Err(format!("parse mode {mode:?}, not 0 to 5")),
        },
        scs: flag("standard_conforming_strings", scs)?,
        bq: match bq {
            "0" => BackslashQuote::Off,
            "1" => BackslashQuote::On,
            "2" => BackslashQuote::SafeEncoding,
            _ => return Err(format!("backslash_quote {bq:?}, not 0 to 2")),
        },
        esw: flag("escape_string_warning", esw)?,
        encoding,
        kind,
        app,
        len: len
            .parse()
            .map_err(|_| format!("length {len:?}, not a number"))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(fields: &str, text: &str) -> Vec<u8> {
        format!("T1\t{fields}\t{}\n{text}\n", text.len()).into_bytes()
    }

    #[test]
    fn a_header_is_read() {
        let h = header("T1\t2\t1\t2\t1\tUTF8\tclient backend\tpg_regress/plpgsql\t5")
            .expect("a header");
        assert_eq!(
            h,
            Header {
                mode: Mode::PlpgsqlExpr,
                scs: true,
                bq: BackslashQuote::SafeEncoding,
                esw: true,
                encoding: "UTF8",
                kind: "client backend",
                app: "pg_regress/plpgsql",
                len: 5,
            }
        );
        for bad in [
            "T2\t0\t1\t2\t1\tUTF8\tk\ta\t1",
            "T1\t6\t1\t2\t1\tUTF8\tk\ta\t1",
            "T1\t0\t2\t2\t1\tUTF8\tk\ta\t1",
            "T1\t0\t1\t3\t1\tUTF8\tk\ta\t1",
            "T1\t0\t1\t2\t1\tUTF8\tk\ta\t-1",
            "T1\t0\t1\t2\t1\tUTF8\tk\t1",
        ] {
            assert!(header(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn records_are_kept_once_with_the_least_label() {
        let mut seen = Seen::default();
        let mut a = record("0\t1\t2\t1\tUTF8\tclient backend\tpg_regress/b", "SELECT 1");
        a.extend(record(
            "2\t1\t2\t1\tUTF8\tclient backend\tpg_regress/b",
            "x\n+ 1",
        ));
        // Another process: the same input, then the same text with
        // another setting, then a record in another encoding.
        let mut b = record("0\t1\t2\t1\tUTF8\tclient backend\tpg_regress/a", "SELECT 1");
        b.extend(record(
            "0\t1\t0\t1\tUTF8\tclient backend\tpg_regress/a",
            "SELECT 1",
        ));
        b.extend(record(
            "0\t1\t2\t1\tSQL_ASCII\tclient backend\t",
            "SELECT 2",
        ));
        b.extend(record("0\t1\t2\t1\tUTF8\tstandalone backend\t", ""));
        seen.file(&a).expect("a");
        seen.file(&b).expect("b");
        let c = seen.finish();
        assert_eq!(c.records, 6);
        assert_eq!(c.other_encodings.get("SQL_ASCII"), Some(&1));
        let got: Vec<(&str, Mode, BackslashQuote, &str, usize)> = c
            .inputs
            .iter()
            .map(|i| {
                (
                    i.sql.as_str(),
                    i.mode,
                    i.gucs.backslash_quote,
                    i.label.as_str(),
                    i.count,
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (
                    "",
                    Mode::Default,
                    BackslashQuote::SafeEncoding,
                    "standalone backend",
                    1
                ),
                (
                    "SELECT 1",
                    Mode::Default,
                    BackslashQuote::Off,
                    "pg_regress/a (client backend)",
                    1
                ),
                (
                    "SELECT 1",
                    Mode::Default,
                    BackslashQuote::SafeEncoding,
                    "pg_regress/a (client backend)",
                    2
                ),
                (
                    "x\n+ 1",
                    Mode::PlpgsqlExpr,
                    BackslashQuote::SafeEncoding,
                    "pg_regress/b (client backend)",
                    1
                ),
            ]
        );
    }

    #[test]
    fn a_file_cut_inside_its_last_record_keeps_the_others() {
        let whole = record("0\t1\t2\t1\tUTF8\tclient backend\t", "SELECT 1");
        for cut in [5, whole.len() - 3, whole.len() - 1] {
            let mut bytes = record("0\t1\t2\t1\tUTF8\tclient backend\t", "SELECT 2");
            bytes.extend(whole.get(..cut).expect("a cut"));
            let mut seen = Seen::default();
            seen.file(&bytes).expect("cut");
            let c = seen.finish();
            assert_eq!(
                (c.records, c.cut, c.inputs.len()),
                (1, 1, 1),
                "cut at {cut}"
            );
        }
        // A record whose length is wrong is an error, not a cut.
        let mut seen = Seen::default();
        let bad = b"T1\t0\t1\t2\t1\tUTF8\tk\t\t3\nSELECT 1\n".to_vec();
        assert!(seen.file(&bad).is_err());
        // So is a record cut short with another after it, which two
        // processes with one pid would leave in one file: the patch gives
        // each process a file of its own.
        let mut bytes = whole.get(..whole.len() - 3).expect("a cut").to_vec();
        bytes.extend(record("0\t1\t2\t1\tUTF8\tclient backend\t", "SELECT 2"));
        assert!(Seen::default().file(&bytes).is_err());
    }

    #[test]
    fn text_that_is_not_utf8_is_left_out() {
        let mut bytes = b"T1\t0\t1\t2\t1\tUTF8\tk\t\t2\n\xff\xfe\n".to_vec();
        bytes.extend(record("0\t1\t2\t1\tUTF8\tk\t", "SELECT 1"));
        let mut seen = Seen::default();
        seen.file(&bytes).expect("read");
        let c = seen.finish();
        assert_eq!((c.records, c.not_utf8, c.inputs.len()), (2, 1, 1));
    }

    #[test]
    fn a_collection_of_another_pin_is_refused() {
        let dir =
            std::env::temp_dir().join(format!("pg-difftest-collected-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("raw")).expect("dir");
        std::fs::write(dir.join("info"), "tag: REL_17_0\ncommit: 0123\n").expect("info");
        let err = read(&dir).expect_err("another pin");
        assert!(err.contains("not of this build's pin"), "{err}");
        let (_, tag, commit) = paths::pin().expect("pin");
        std::fs::write(dir.join("info"), format!("tag: {tag}\ncommit: {commit}\n")).expect("info");
        std::fs::write(
            dir.join("raw/12.raw"),
            record("1\t1\t2\t1\tUTF8\tclient backend\tpsql", "int4[]"),
        )
        .expect("raw");
        // A later process with the same pid.
        std::fs::write(
            dir.join("raw/12-1.raw"),
            record("0\t1\t2\t1\tUTF8\tclient backend\tpsql", "SELECT 1"),
        )
        .expect("raw");
        std::fs::write(dir.join("raw/notes.txt"), "not a record").expect("other");
        let c = read(&dir).expect("this pin");
        std::fs::remove_dir_all(&dir).expect("clean");
        assert_eq!((c.files, c.records), (2, 2));
        let modes: Vec<Mode> = c.inputs.iter().map(|i| i.mode).collect();
        assert_eq!(modes, [Mode::Default, Mode::TypeName]);
        assert_eq!(
            c.summary(),
            "collected: 2 records from 2 processes, 2 distinct inputs, 1 of them in the default \
             parse mode"
        );
    }
}
