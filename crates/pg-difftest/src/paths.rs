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

/// The active pin: `(feature, tag, commit)` from `/pins.tsv`, such as
/// `("pg18", "REL_18_7", "f5c41f66...")`.
pub fn pin() -> Result<(String, String, String), String> {
    let path = workspace_root()?.join("pins.tsv");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .find_map(|l| {
            let mut fields = l.split('\t');
            match (fields.next(), fields.next(), fields.next()) {
                (Some(feature @ "pg18"), Some(tag), Some(commit)) => {
                    Some((feature.to_owned(), tag.to_owned(), commit.to_owned()))
                }
                _ => None,
            }
        })
        .ok_or_else(|| format!("{}: no pg18 line", path.display()))
}

/// The PostgreSQL source tree at the pin, as
/// `crates/pg-oracle/scripts/build-pg.sh` leaves it in the cache:
/// `$TURSO_PG_PARSER_CACHE/postgres/<tag>-<commit>`, by default under
/// `~/.cache/turso-pg-parser`.
pub fn pg_tree() -> Result<PathBuf, String> {
    let cache = match std::env::var_os("TURSO_PG_PARSER_CACHE") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME").ok_or("HOME is not set")?)
            .join(".cache/turso-pg-parser"),
    };
    let (_, tag, commit) = pin()?;
    let dir = cache.join("postgres").join(format!("{tag}-{commit}"));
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
