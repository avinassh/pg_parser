//! The vendored PostgreSQL files under `vendor/postgres/<feature>/` and the
//! `SHA256SUMS` that `scripts/vendor-pg.sh` writes beside them.

use std::path::{Path, PathBuf};

/// `vendor/postgres/<feature>`.
pub fn dir(root: &Path, feature: &str) -> PathBuf {
    root.join("vendor/postgres").join(feature)
}

/// The `(hash, path)` lines of `SHA256SUMS`, paths relative to [`dir`].
pub fn sums(root: &Path, feature: &str) -> Result<Vec<(String, String)>, String> {
    let path = dir(root, feature).join("SHA256SUMS");
    let text =
        std::fs::read_to_string(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    text.lines()
        .enumerate()
        .map(|(n, line)| {
            // sha256sum's text format: 64 hex digits, two spaces, the path.
            match line.split_once("  ") {
                Some((hash, file))
                    if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) =>
                {
                    Ok((hash.to_owned(), file.to_owned()))
                }
                _ => Err(format!(
                    "{}:{}: not a sha256sum line",
                    path.display(),
                    n + 1
                )),
            }
        })
        .collect()
}

/// The hash `SHA256SUMS` records for one vendored file, such as
/// `src/backend/parser/gram.y`.
pub fn sum_of(root: &Path, feature: &str, file: &str) -> Result<String, String> {
    sums(root, feature)?
        .into_iter()
        .find(|(_, f)| f == file)
        .map(|(hash, _)| hash)
        .ok_or_else(|| format!("vendor/postgres/{feature}/SHA256SUMS does not list {file}"))
}

/// Check the vendored files against `SHA256SUMS`, both ways: every listed
/// file has its recorded hash, and every file is listed (except
/// `SHA256SUMS` and `PIN` themselves). Returns one line per problem.
pub fn verify(root: &Path, feature: &str) -> Result<Vec<String>, String> {
    let base = dir(root, feature);
    let sums = sums(root, feature)?;
    let mut problems = Vec::new();
    for (hash, file) in &sums {
        match std::fs::read(base.join(file)) {
            Ok(bytes) if crate::sha256::hex(&bytes) == *hash => {}
            Ok(_) => problems.push(format!(
                "vendor/postgres/{feature}/{file} differs from SHA256SUMS (edited by hand?)"
            )),
            Err(e) => problems.push(format!("vendor/postgres/{feature}/{file}: {e}")),
        }
    }
    let mut found = Vec::new();
    list_files(&base, &base, &mut found)?;
    for file in found {
        if file != "SHA256SUMS" && file != "PIN" && !sums.iter().any(|(_, f)| *f == file) {
            problems.push(format!(
                "vendor/postgres/{feature}/{file} is not listed in SHA256SUMS"
            ));
        }
    }
    Ok(problems)
}

/// Every file under `dir`, as `/`-separated paths relative to `base`.
fn list_files(base: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
    // A work list, not recursion (AGENT.md rule 5 is about trees, but the
    // habit costs nothing here).
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let entries =
            std::fs::read_dir(&dir).map_err(|e| format!("reading {}: {e}", dir.display()))?;
        for entry in entries {
            let path = entry
                .map_err(|e| format!("reading {}: {e}", dir.display()))?
                .path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let rel = path.strip_prefix(base).map_err(|e| e.to_string())?;
                let parts: Vec<_> = rel.iter().map(|p| p.to_string_lossy()).collect();
                out.push(parts.join("/"));
            }
        }
    }
    out.sort();
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// Real files against `sha256sum`'s output, which also tests our
    /// SHA-256 on inputs of many sizes.
    #[test]
    fn vendored_pg18_files_match_their_sha256sums() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let problems = super::verify(root, "pg18").unwrap();
        assert!(problems.is_empty(), "{problems:#?}");
        assert!(super::sums(root, "pg18").unwrap().len() > 30);
    }
}
