//! Where things are: the workspace, its `target/` directory, the pin, and
//! the PostgreSQL source tree the oracle's build left in the cache.

use std::path::{Path, PathBuf};

/// The repository root (this crate is `crates/pg-difftest`).
pub fn workspace_root() -> Result<PathBuf, String> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .map(Path::to_path_buf)
        .ok_or_else(|| "cannot find the workspace root".into())
}

/// `$CARGO_TARGET_DIR/pg-difftest`, or `target/pg-difftest` in the
/// workspace: where the files too large to check in go.
pub fn output_dir() -> Result<PathBuf, String> {
    let target = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => workspace_root()?.join("target"),
    };
    Ok(target.join("pg-difftest"))
}

/// The feature of the major this build targets, as `/pins.tsv` names it:
/// `pg18` or `pg19`.
pub const FEATURE: &str = pg_grammar_tables::active::FEATURE;

/// The active pin: `(feature, tag, commit)` from `/pins.tsv` for the
/// build's major ([`FEATURE`]), such as `("pg18", "REL_18_7",
/// "f5c41f66...")`.
pub fn pin() -> Result<(String, String, String), String> {
    let path = workspace_root()?.join("pins.tsv");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .find_map(|l| {
            let mut fields = l.split('\t');
            match (fields.next(), fields.next(), fields.next()) {
                (Some(feature), Some(tag), Some(commit)) if feature == FEATURE => {
                    Some((feature.to_owned(), tag.to_owned(), commit.to_owned()))
                }
                _ => None,
            }
        })
        .ok_or_else(|| format!("{}: no {FEATURE} line", path.display()))
}

/// The crates' default major (their `default` feature in Cargo.toml),
/// which commands name without flags.
const DEFAULT_FEATURE: &str = "pg18";

/// The cargo flags that build pg-difftest for this build's major with
/// `features`, for the commands that files and messages print: `--features
/// oracle` for the default major, `--no-default-features --features
/// pg19,oracle` for PostgreSQL 19; empty for the default major and no
/// features.
pub fn cargo_flags(features: &[&str]) -> String {
    let mut all: Vec<&str> = Vec::new();
    let mut out = String::new();
    if FEATURE != DEFAULT_FEATURE {
        out.push_str("--no-default-features");
        all.push(FEATURE);
    }
    all.extend(features);
    if !all.is_empty() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str("--features ");
        out.push_str(&all.join(","));
    }
    out
}

/// A file of this build's major: `pattern` with `{pg}` replaced by
/// [`FEATURE`], from the workspace root. Golden files, corpus manifests,
/// baselines, the coverage list and the known differences all exist once
/// per major (decision D69).
pub fn of_major(pattern: &str) -> String {
    pattern.replace("{pg}", FEATURE)
}

/// The cache that the oracle's build and the external sources' fetch
/// share: `$TURSO_PG_PARSER_CACHE`, by default `~/.cache/turso-pg-parser`.
pub fn cache_dir() -> Result<PathBuf, String> {
    Ok(match std::env::var_os("TURSO_PG_PARSER_CACHE") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME").ok_or("HOME is not set")?)
            .join(".cache/turso-pg-parser"),
    })
}

/// The PostgreSQL source tree at the pin, as
/// `crates/pg-oracle/scripts/build-pg.sh` leaves it in the cache:
/// `$TURSO_PG_PARSER_CACHE/postgres/<tag>-<commit>`, by default under
/// `~/.cache/turso-pg-parser`.
pub fn pg_tree() -> Result<PathBuf, String> {
    let (_, tag, commit) = pin()?;
    let dir = cache_dir()?
        .join("postgres")
        .join(format!("{tag}-{commit}"));
    if dir.join("src/test/regress/sql").is_dir() {
        Ok(dir)
    } else {
        Err(format!(
            "no PostgreSQL source tree at {} (build the oracle first: \
             cargo test -p pg-oracle --features oracle)",
            dir.display()
        ))
    }
}

/// Creates the parent directory of `path` and writes `contents` to it.
pub fn write_file(path: &Path, contents: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, contents).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn cargo_flags_name_the_major_unless_it_is_the_default() {
        if super::FEATURE == "pg18" {
            assert_eq!(super::cargo_flags(&[]), "");
            assert_eq!(super::cargo_flags(&["oracle"]), "--features oracle");
        } else {
            let pg = super::FEATURE;
            assert_eq!(
                super::cargo_flags(&[]),
                format!("--no-default-features --features {pg}")
            );
            assert_eq!(
                super::cargo_flags(&["oracle"]),
                format!("--no-default-features --features {pg},oracle")
            );
        }
    }
}
