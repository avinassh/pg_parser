//! `cargo xtask stack-sizes [--pg NN] [--dev] [--top N] [--toolchain
//! NAME]`: the frame of each function of the four parser crates and
//! pg-deparse, as the compiler laid it out (TODO.md item 9, decision D89).
//!
//! `pg-difftest stack` measures the most stack that their entry
//! points use, on every input set, and fails above a budget. This says
//! where that stack goes. It builds pg-parser's `panic_probe` example
//! (decision D88), which calls the entry points through pointers that the
//! compiler cannot see, with nightly's `-Z emit-stack-sizes`, in
//! `target/stack-sizes/`: LLVM writes each function's frame into the
//! binary's `.stack_sizes` section, and `llvm-readobj --stack-sizes`
//! reads it, as turso's stack-sizes workflow does for tursodb. A function
//! inlined into another has no frame of its own; its locals are in its
//! caller's. The release profile is the default, `--dev` builds the dev
//! profile, whose frames are far larger.
//!
//! The frames depend on the compiler, so the build runs on the nightly
//! that [`NIGHTLY`] pins, through rustup (`rustup toolchain install
//! nightly-2026-12-20 --profile minimal`), or on `--toolchain NAME`. It
//! reports; it does not fail on a size. It needs `llvm-readobj`
//! (`sudo apt-get install -y llvm` on Ubuntu), a versioned
//! `llvm-readobj-NN`, or the program `LLVM_READOBJ` names.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::CmdResult;
use crate::panics::{is_ours, llvm_tool};

/// The nightly that builds the probe (decision D89), and that CI's fuzz
/// job and fuzz.yml fuzz on (decision D109): a test below checks that
/// they and the commands that run them name no other.
pub const NIGHTLY: &str = "nightly-2026-12-20";

/// How many of the largest frames the report lists by default.
const TOP: usize = 25;

/// Frames from this size up are counted in the report's summary.
const LARGE: u64 = 256;

pub fn run(root: &Path, args: &[String]) -> CmdResult {
    let mut dev = false;
    let mut top = TOP;
    let mut toolchain = NIGHTLY.to_string();
    let mut pg_args = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dev" => dev = true,
            "--top" => {
                top = args
                    .next()
                    .and_then(|n| n.parse().ok())
                    .ok_or("--top needs a number")?;
            }
            "--toolchain" => toolchain = args.next().cloned().ok_or("--toolchain needs a name")?,
            _ => pg_args.push(arg.clone()),
        }
    }
    let feature = crate::pg_feature(&pg_args)?;
    let bin = build_probe(root, &feature, &toolchain, dev)?;
    let mut frames: Vec<(u64, String)> = read_frames(&bin)?
        .into_iter()
        .filter(|(_, name)| is_ours(name))
        .collect();
    frames.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let large = frames.iter().filter(|(size, _)| *size >= LARGE).count();
    println!(
        "stack-sizes: {feature}, {} profile, {toolchain}: {} functions of the four parser \
         crates and pg-deparse, {large} with a frame of {LARGE} bytes or more; the {} largest:",
        if dev { "dev" } else { "release" },
        frames.len(),
        top.min(frames.len()),
    );
    for (size, name) in frames.iter().take(top) {
        println!("{size:>8}  {name}");
    }
    Ok(())
}

/// Build the probe with `-Z emit-stack-sizes` on `toolchain`, in a target
/// directory of its own.
fn build_probe(root: &Path, feature: &str, toolchain: &str, dev: bool) -> Result<PathBuf, String> {
    let target = root.join("target/stack-sizes");
    let mut cmd = Command::new("rustup");
    cmd.current_dir(root)
        .args(["run", toolchain, "cargo", "build"])
        .args(["-p", "pg-parser", "--example", "panic_probe"])
        .env("CARGO_TARGET_DIR", &target)
        .env("RUSTFLAGS", "-Zemit-stack-sizes");
    if !dev {
        cmd.arg("--release");
    }
    if feature != format!("pg{}", crate::DEFAULT_MAJOR) {
        cmd.args(["--no-default-features", "--features", feature]);
    }
    let status = cmd
        .status()
        .map_err(|e| format!("running rustup, which runs {toolchain}: {e}"))?;
    if !status.success() {
        return Err(format!(
            "building the probe on {toolchain} failed ({status}); is it installed? \
             `rustup toolchain install {toolchain} --profile minimal`"
        ));
    }
    let profile = if dev { "debug" } else { "release" };
    Ok(target.join(profile).join("examples/panic_probe"))
}

/// Every function's frame in `bin`, from `llvm-readobj --stack-sizes`.
fn read_frames(bin: &Path) -> Result<Vec<(u64, String)>, String> {
    let readobj = llvm_tool("llvm-readobj", "LLVM_READOBJ")?;
    let out = Command::new(&readobj)
        .args(["--stack-sizes", "--demangle"])
        .arg(bin)
        .output()
        .map_err(|e| format!("running {readobj}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{readobj} failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let frames = parse_stack_sizes(&String::from_utf8_lossy(&out.stdout));
    if frames.is_empty() {
        return Err(format!(
            "{} has no frames in a .stack_sizes section",
            bin.display()
        ));
    }
    Ok(frames)
}

/// The entries of `llvm-readobj --stack-sizes`'s output:
///
/// ```text
///   Entry {
///     Functions: [<pg_parser::Parser>::parse]
///     Size: 0x528
///   }
/// ```
///
/// A function's name holds commas when it has generic arguments, so the
/// brackets' text is taken whole.
fn parse_stack_sizes(text: &str) -> Vec<(u64, String)> {
    let mut frames = Vec::new();
    let mut name: Option<&str> = None;
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("Functions: [") {
            name = rest.strip_suffix(']');
        } else if let Some(hex) = line.strip_prefix("Size: 0x") {
            if let (Some(name), Ok(size)) = (name.take(), u64::from_str_radix(hex, 16)) {
                frames.push((size, name.to_string()));
            }
        }
    }
    frames
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The nightlies that a workflow installs or runs: each `+nightly...`
    /// of a cargo command, `toolchain:` value and `rust-toolchain@...`.
    fn nightlies(text: &str) -> Vec<&str> {
        let word = |s: &str| -> usize {
            s.find(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                .unwrap_or(s.len())
        };
        let mut found = Vec::new();
        for marker in ["+", "rust-toolchain@"] {
            for (i, _) in text.match_indices(marker) {
                let rest = &text[i + marker.len()..];
                found.push(&rest[..word(rest)]);
            }
        }
        for line in text.lines() {
            if let Some(value) = line.trim().strip_prefix("toolchain:") {
                found.push(value.trim().trim_matches('"'));
            }
        }
        found.retain(|w| w.starts_with("nightly"));
        found
    }

    /// CI's `stack` and `fuzz` jobs, fuzz.yml, the commands that AGENT.md
    /// and the READMEs of fuzz/findings and fuzz/seeds give, and
    /// scripts/fuzz-seeds.sh run the nightly that builds the probe, so
    /// that one pin moves them all (decision D109).
    #[test]
    fn the_workflows_and_their_commands_run_the_pinned_nightly() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap();
        for name in [
            ".github/workflows/ci.yml",
            ".github/workflows/fuzz.yml",
            "AGENT.md",
            "fuzz/findings/README.md",
            "fuzz/seeds/README.md",
        ] {
            let text = read(name);
            let found = nightlies(&text);
            assert!(!found.is_empty(), "{name} runs no nightly");
            for nightly in found {
                assert_eq!(nightly, NIGHTLY, "{name} runs {nightly}, not {NIGHTLY}");
            }
        }
        let script = read("scripts/fuzz-seeds.sh");
        assert!(
            script.contains(&format!("\nnightly=\"{NIGHTLY}\"\n")),
            "scripts/fuzz-seeds.sh does not run {NIGHTLY}"
        );
        assert_eq!(
            nightlies(
                "dtolnay/rust-toolchain@nightly\ntoolchain: \"nightly-1\"\ncargo +nightly fuzz"
            ),
            ["nightly", "nightly", "nightly-1"]
        );
    }

    #[test]
    fn readobj_entries() {
        let text = "\
File: panic_probe
StackSizes [
  Entry {
    Functions: [<pg_parser::Parser>::parse]
    Size: 0x528
  }
  Entry {
    Functions: [<alloc::raw_vec::RawVec<u8, alloc::alloc::Global>>::grow_one]
    Size: 0x30
  }
  Entry {
    Functions: [_start]
    Size: 0x0
  }
]
";
        assert_eq!(
            parse_stack_sizes(text),
            [
                (1320, "<pg_parser::Parser>::parse".to_string()),
                (
                    48,
                    "<alloc::raw_vec::RawVec<u8, alloc::alloc::Global>>::grow_one".to_string()
                ),
                (0, "_start".to_string()),
            ]
        );
    }
}
