//! `check-fresh` (milestone **M0**, extended as generators appear): check
//! the vendored files against their `SHA256SUMS`, then rerun every generator
//! into a temporary directory and fail on any byte difference from the
//! checked-in files, naming the stale files and the command that regenerates
//! them. It needs no git history, only the pinned Bison.

use std::path::Path;

use crate::tmp::TempDir;

pub fn run(root: &Path) -> super::CmdResult {
    let pins = crate::pin::parse(
        &std::fs::read_to_string(root.join("pins.tsv"))
            .map_err(|e| format!("reading pins.tsv: {e}"))?,
    )?;
    let mut problems = Vec::new();
    for pin in &pins {
        problems.extend(crate::vendored::verify(root, &pin.feature)?);

        let major = pin.feature.trim_start_matches("pg");
        let tmp = TempDir::new("check-fresh")?;
        crate::gen_grammar::generate(root, pin, tmp.path())?;
        problems.extend(compare(
            root,
            tmp.path(),
            &crate::gen_grammar::output_dir(root, &pin.feature),
            crate::gen_grammar::OUTPUTS,
            &format!("cargo xtask gen-grammar --pg {major}"),
        ));

        // gen-keywords and gen-errors write into the same directory.
        let tmp = TempDir::new("check-fresh")?;
        crate::gen_keywords::generate(root, pin, tmp.path())?;
        problems.extend(compare_shared(
            root,
            tmp.path(),
            &crate::gen_keywords::output_dir(root, &pin.feature),
            crate::gen_keywords::OUTPUTS,
            crate::gen_errors::OUTPUTS,
            &format!("cargo xtask gen-keywords --pg {major}"),
        ));

        let tmp = TempDir::new("check-fresh-errors")?;
        crate::gen_errors::generate(root, pin, tmp.path())?;
        problems.extend(compare_shared(
            root,
            tmp.path(),
            &crate::gen_errors::output_dir(root, &pin.feature),
            crate::gen_errors::OUTPUTS,
            crate::gen_keywords::OUTPUTS,
            &format!("cargo xtask gen-errors --pg {major}"),
        ));

        let tmp = TempDir::new("check-fresh-ast")?;
        crate::gen_ast::generate(root, pin, tmp.path())?;
        problems.extend(compare(
            root,
            tmp.path(),
            &crate::gen_ast::output_dir(root, &pin.feature),
            crate::gen_ast::OUTPUTS,
            &format!(
                "cargo xtask gen-ast --pg {}",
                pin.feature.trim_start_matches("pg")
            ),
        ));

        let tmp = TempDir::new("check-fresh-node-text")?;
        crate::gen_node_text::generate(root, pin, tmp.path())?;
        problems.extend(compare(
            root,
            tmp.path(),
            &crate::gen_node_text::output_dir(root, &pin.feature),
            crate::gen_node_text::OUTPUTS,
            &format!("cargo xtask gen-node-text --pg {major}"),
        ));

        // gen-actions writes one file per group of actions, so its list of
        // outputs comes from the run.
        let tmp = TempDir::new("check-fresh-actions")?;
        let generated = crate::gen_actions::generate(root, pin, tmp.path())?;
        let files: Vec<&str> = generated.files.iter().map(String::as_str).collect();
        problems.extend(compare(
            root,
            tmp.path(),
            &crate::gen_actions::output_dir(root, &pin.feature),
            &files,
            &format!("cargo xtask gen-actions --pg {major}"),
        ));
    }
    if problems.is_empty() {
        println!("check-fresh: generated and vendored files are up to date");
        Ok(())
    } else {
        Err(format!("stale files:\n  {}", problems.join("\n  ")))
    }
}

/// Compare each of `files` in `fresh` with its checked-in copy in `dir`, and
/// make sure `dir` holds nothing else except a hand-written `README.md`.
fn compare(root: &Path, fresh: &Path, dir: &Path, files: &[&str], command: &str) -> Vec<String> {
    compare_shared(root, fresh, dir, files, &[], command)
}

/// [`compare`] for a directory that another generator writes `others`
/// into as well.
fn compare_shared(
    root: &Path,
    fresh: &Path,
    dir: &Path,
    files: &[&str],
    others: &[&str],
    command: &str,
) -> Vec<String> {
    let shown = dir.strip_prefix(root).unwrap_or(dir).display().to_string();
    let mut problems = Vec::new();
    for file in files {
        let new = std::fs::read(fresh.join(file));
        let old = std::fs::read(dir.join(file));
        match (new, old) {
            (Ok(new), Ok(old)) if new == old => {}
            (Ok(_), Ok(_)) => problems.push(format!("{shown}/{file} is stale; run `{command}`")),
            (Ok(_), Err(_)) => problems.push(format!("{shown}/{file} is missing; run `{command}`")),
            (Err(e), _) => problems.push(format!("{file} was not generated: {e}")),
        }
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name != "README.md"
                && !files.contains(&name.as_str())
                && !others.contains(&name.as_str())
            {
                problems.push(format!(
                    "{shown}/{name} is not written by `{command}`; remove it"
                ));
            }
        }
    }
    problems
}
