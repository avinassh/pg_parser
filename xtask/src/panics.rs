//! `cargo xtask panics [--pg NN] [--list]`: every call in the compiled
//! parser and deparser that can panic, each matched with the reason it
//! stays (TODO.md item 10, decision D88).
//!
//! The lints of the four parser crates and of pg-deparse
//! (`clippy::indexing_slicing`, `clippy::expect_used` and the others,
//! outside tests) see the source. This sees what the compiler kept, as
//! findpanics does (<https://github.com/philipc/findpanics>). It builds
//! pg-parser's `panic_probe` example, which calls what turso calls and
//! pg-deparse's public functions, in release with line tables, in
//! `target/panics/`, and reads the binary:
//!
//! 1. `objdump -d` gives every function and every direct call and jump in
//!    it. A call through the GOT, as a position-independent executable
//!    makes into another crate, is resolved through the slot's
//!    `R_X86_64_RELATIVE` relocation (`readelf -r`). A call through a
//!    register is not followed: its targets, closures and trait methods,
//!    are functions of their own, read with the rest.
//! 2. The functions that panic are the standard library's panic entry
//!    points (`core::panicking`, `Option::expect`'s `expect_failed`, the
//!    slice and `str` index failures, ...) and every function of the
//!    standard library that calls one, transitively.
//! 3. `llvm-addr2line -i` places each call to such a function: the
//!    innermost inlined frame in one of those five crates gives the
//!    file and the function. A call without one is the standard library's
//!    own, and makes the function it is in panic. (GNU addr2line 2.42
//!    gives no line for some of rustc's code, so LLVM's is used:
//!    `llvm-addr2line`, or a versioned `llvm-addr2line-NN`, or the program
//!    `LLVM_ADDR2LINE` names.) Where LLVM merged the panics of several
//!    inlined calls into one, the call has line 0 in the function they
//!    were inlined into. Its `core::panic::Location` argument, the file
//!    and line that the panic would report, then places it: the `lea`
//!    that loads it is read from the instructions just before the call,
//!    and the function from another call's frame on the same line.
//! 4. Each (file, function, class) found must match an entry of
//!    `xtask/panics.tsv`, which says why the call cannot panic on any
//!    input, and each entry must match something found.
//!
//! Three classes of call: `panic` (an index, an `expect`, an assertion),
//! `alloc` (allocation: `handle_alloc_error` aborts and a capacity
//! overflow panics, where PostgreSQL would fail with "out of memory") and
//! `fmt` (formatting into a `String`, which fails only if a `Display` impl
//! does). Paths are written with `pgNN` for `pg18` and `pg19`, so one
//! list serves every major, and a function by the last segment of its
//! path, without generic arguments (`get`, `lappend`, `{closure#0}`).
//!
//! x86-64 Linux only, with GNU binutils (`objdump`, `readelf`) and
//! `llvm-addr2line`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::CmdResult;

/// The crates whose code the scan reports.
const CRATES: [&str; 5] = [
    "pg-grammar-tables",
    "pg-lexer",
    "pg-ast",
    "pg-parser",
    "pg-deparse",
];

/// Their names in symbols.
const CRATE_PATHS: [&str; 5] = [
    "pg_grammar_tables::",
    "pg_lexer::",
    "pg_ast::",
    "pg_parser::",
    "pg_deparse::",
];

/// The list of places that stay, relative to the repository root.
const LIST: &str = "xtask/panics.tsv";

/// What a call can lead to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Class {
    Panic,
    Alloc,
    Fmt,
}

impl Class {
    const ALL: [Class; 3] = [Class::Panic, Class::Alloc, Class::Fmt];

    fn bit(self) -> u8 {
        1 << self as u8
    }

    fn name(self) -> &'static str {
        match self {
            Class::Panic => "panic",
            Class::Alloc => "alloc",
            Class::Fmt => "fmt",
        }
    }

    fn parse(s: &str) -> Option<Class> {
        Class::ALL.into_iter().find(|c| c.name() == s)
    }
}

/// The class of a standard-library function that the scan stops at, if
/// it is one.
fn root(name: &str) -> Option<Class> {
    const ALLOC: [&str; 4] = [
        "alloc::raw_vec::capacity_overflow",
        "alloc::raw_vec::handle_error",
        "alloc::alloc::handle_alloc_error",
        "std::alloc::",
    ];
    const PANIC: [&str; 9] = [
        "core::panicking::",
        "std::panicking::",
        "core::option::unwrap_failed",
        "core::option::expect_failed",
        "core::result::unwrap_failed",
        "core::slice::index::slice_",
        "core::str::slice_error_fail",
        "core::cell::panic_",
        "std::rt::",
    ];
    if ALLOC.iter().any(|p| name.starts_with(p)) {
        Some(Class::Alloc)
    } else if name.starts_with("core::fmt::")
        || name.starts_with("alloc::fmt::")
        || name.contains("SpecToString")
    {
        Some(Class::Fmt)
    } else if PANIC.iter().any(|p| name.starts_with(p))
        || name.ends_with("::assert_failed")
        || name.contains("len_mismatch_fail")
        || name.contains("do_panic")
    {
        Some(Class::Panic)
    } else {
        None
    }
}

/// A function of one of [`CRATES`], or a trait impl for their types.
pub(crate) fn is_ours(name: &str) -> bool {
    let name = name.strip_prefix('<').unwrap_or(name);
    CRATE_PATHS.iter().any(|p| name.starts_with(p))
}

/// The last segment of `name`'s path, without generic arguments or a
/// symbol hash, as the list writes it: inlined frames come with short
/// names and outermost ones with whole paths, and this is what both
/// share.
fn normalize_function(name: &str) -> String {
    let path = strip_generics(name);
    // `<pg_ast::list::ListPool as core::clone::Clone>::clone`: the
    // qualified type goes with the rest of the path.
    let mut depth = 0usize;
    let mut last = 0;
    let bytes = path.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'<' => depth += 1,
            b'>' => depth = depth.saturating_sub(1),
            b':' if depth == 0 && bytes.get(i + 1) == Some(&b':') => last = i + 2,
            _ => {}
        }
    }
    path[last..].to_string()
}

/// `name` without generic arguments or a legacy symbol's hash.
fn strip_generics(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut skip = 0usize;
    let mut prev = ' ';
    for c in name.chars() {
        if skip > 0 {
            match c {
                '<' => skip += 1,
                '>' => skip -= 1,
                _ => {}
            }
        } else if c == '<' && (prev.is_alphanumeric() || prev == '_' || prev == ':') {
            skip = 1;
            if out.ends_with("::") {
                out.truncate(out.len() - 2);
            }
        } else {
            out.push(c);
        }
        prev = c;
    }
    // A legacy symbol's hash.
    if let Some(i) = out.rfind("::h") {
        if out.len() - i == 19 && out[i + 3..].bytes().all(|b| b.is_ascii_hexdigit()) {
            out.truncate(i);
        }
    }
    out
}

/// `path` from `crates/` on, if it is in the code of one of [`CRATES`]
/// (not their tests, benches or examples).
fn our_file(path: &str) -> Option<String> {
    let i = path.find("crates/")?;
    let rel = &path[i..];
    let rest = rel.strip_prefix("crates/")?;
    let (krate, inner) = rest.split_once('/')?;
    if !CRATES.contains(&krate) || !(inner.starts_with("src/") || inner.starts_with("generated/")) {
        return None;
    }
    Some(rel.replace("/pg18/", "/pgNN/").replace("/pg19/", "/pgNN/"))
}

/// One function of the binary.
struct Function {
    name: String,
    ours: bool,
}

/// A call or jump from one function to the start of another.
struct Call {
    addr: u64,
    from: usize,
    to: usize,
    /// The addresses that `lea` instructions load between the last
    /// control transfer and this one, with each `lea`'s own address: the
    /// call's arguments, its `Location` among them.
    leas: Leas,
}

/// (address of the `lea`, address it loads), in order.
type Leas = Vec<(u64, u64)>;

/// The binary's code, as `disassemble` reads it.
struct Code {
    functions: Vec<Function>,
    calls: Vec<Call>,
    /// Every address that a direct call or jump goes to.
    targets: BTreeSet<u64>,
}

/// A place in our code: its file, its function and the line of each call.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    class: Class,
    file: String,
    function: String,
}

/// An entry of the list.
struct Entry {
    line: usize,
    file: String,
    function: String,
    class: Class,
}

impl Entry {
    fn matches(&self, p: &Place) -> bool {
        self.class == p.class
            && (self.file == "*" || self.file == p.file)
            && (self.function == "*" || self.function == p.function)
    }
}

pub fn run(root: &Path, args: &[String]) -> CmdResult {
    let mut list_all = false;
    let mut pg_args = Vec::new();
    for a in args {
        if a == "--list" {
            list_all = true;
        } else {
            pg_args.push(a.clone());
        }
    }
    let feature = crate::pg_feature(&pg_args)?;
    let bin = build_probe(root, &feature)?;
    let slots = relocations(&bin)?;
    let code = disassemble(&bin, &slots)?;
    let elf = Elf::read(&bin)?;
    let (places, total) = find(&bin, &code, &Statics { elf, slots })?;
    let entries = load_list(root)?;

    let mut unexplained = Vec::new();
    let mut used = vec![false; entries.len()];
    for (place, lines) in &places {
        match entries.iter().position(|e| e.matches(place)) {
            Some(i) => used[i] = true,
            None => unexplained.push((place, lines)),
        }
    }
    let stale: Vec<&Entry> = entries
        .iter()
        .zip(&used)
        .filter(|(_, used)| !**used)
        .map(|(e, _)| e)
        .collect();

    if list_all {
        for (place, lines) in &places {
            println!("{}", describe(place, lines));
        }
    }
    let mut by_class = BTreeMap::new();
    for place in places.keys() {
        *by_class.entry(place.class).or_insert(0usize) += 1;
    }
    let counts: Vec<String> = by_class
        .iter()
        .map(|(c, n)| format!("{n} {}", c.name()))
        .collect();
    println!(
        "panics: {feature}: {total} calls that can panic, in {} places ({}); {} entries in {LIST}",
        places.len(),
        counts.join(", "),
        entries.len()
    );
    if unexplained.is_empty() && stale.is_empty() {
        return Ok(());
    }
    let mut msg = String::new();
    if !unexplained.is_empty() {
        let _ = writeln!(
            msg,
            "places that can panic without a reason in {LIST} ({}): remove the panic, or add \
             a line that says why no input reaches it (decision D88):",
            unexplained.len()
        );
        for (place, lines) in unexplained {
            let _ = writeln!(msg, "  {}", describe(place, lines));
        }
    }
    if !stale.is_empty() {
        let _ = writeln!(
            msg,
            "entries of {LIST} that match nothing ({}); delete them:",
            stale.len()
        );
        for e in stale {
            let _ = writeln!(
                msg,
                "  line {}: {}\t{}\t{}",
                e.line,
                e.file,
                e.function,
                e.class.name()
            );
        }
    }
    Err(msg)
}

fn describe(place: &Place, lines: &BTreeMap<u32, usize>) -> String {
    let calls: usize = lines.values().sum();
    let lines: Vec<String> = lines.keys().map(u32::to_string).collect();
    format!(
        "{}\t{}\t{}\t(lines {}; {calls} calls)",
        place.file,
        place.function,
        place.class.name(),
        lines.join(", ")
    )
}

/// Build the probe in release with line tables, in a target directory of
/// its own so that the usual release build is not rebuilt.
fn build_probe(root: &Path, feature: &str) -> Result<PathBuf, String> {
    let target = root.join("target/panics");
    let mut cmd = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cmd.current_dir(root)
        .args([
            "build",
            "--release",
            "-p",
            "pg-parser",
            "--example",
            "panic_probe",
        ])
        .env("CARGO_TARGET_DIR", &target)
        .env("CARGO_PROFILE_RELEASE_DEBUG", "line-tables-only");
    if feature != format!("pg{}", crate::DEFAULT_MAJOR) {
        cmd.args(["--no-default-features", "--features", feature]);
    }
    let status = cmd
        .status()
        .map_err(|e| format!("running cargo build: {e}"))?;
    if !status.success() {
        return Err(format!("building the probe failed: {status}"));
    }
    Ok(target.join("release/examples/panic_probe"))
}

/// Every function of `bin`, and every call or jump from one to the start
/// of another.
fn disassemble(bin: &Path, slots: &HashMap<u64, u64>) -> Result<Code, String> {
    let mut child = Command::new("objdump")
        .args(["-d", "-C", "-w", "--no-show-raw-insn"])
        .arg(bin)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("running objdump (GNU binutils): {e}"))?;
    let stdout = child.stdout.take().ok_or("objdump has no stdout")?;
    let mut functions = Vec::new();
    let mut starts: HashMap<u64, usize> = HashMap::new();
    // Each branch: (address, function index, target, whether direct),
    // and the leas before it.
    let mut raw: Vec<((u64, usize, u64), Leas)> = Vec::new();
    let mut targets = BTreeSet::new();
    let mut leas = Vec::new();
    for line in BufReader::new(stdout).lines() {
        let line = line.map_err(|e| format!("reading objdump's output: {e}"))?;
        if let Some((addr, name)) = function_header(&line) {
            starts.insert(addr, functions.len());
            functions.push(Function {
                ours: is_ours(&name),
                name,
            });
            leas.clear();
            continue;
        }
        let Some(from) = functions.len().checked_sub(1) else {
            continue;
        };
        if let Some(lea) = lea(&line) {
            leas.push(lea);
        } else if let Some((addr, target, direct)) = branch(&line, slots) {
            if direct {
                targets.insert(target);
            }
            raw.push(((addr, from, target), std::mem::take(&mut leas)));
        } else if transfers_control(&line) {
            leas.clear();
        }
    }
    let status = child.wait().map_err(|e| format!("objdump: {e}"))?;
    if !status.success() {
        return Err(format!("objdump failed: {status}"));
    }
    let calls = raw
        .into_iter()
        .filter_map(|((addr, from, target), leas)| {
            let to = *starts.get(&target)?;
            (to != from).then_some(Call {
                addr,
                from,
                to,
                leas,
            })
        })
        .collect();
    Ok(Code {
        functions,
        calls,
        targets,
    })
}

/// The address of a `lea` instruction and the address it loads:
/// `  12345:\tlea    0xb0ab8(%rip),%rdx        # 1c3930 <...>`.
fn lea(line: &str) -> Option<(u64, u64)> {
    let (addr, insn) = line.trim_start().split_once(":\t")?;
    if !insn.starts_with("lea ") || !insn.contains("(%rip)") {
        return None;
    }
    let addr = u64::from_str_radix(addr, 16).ok()?;
    let loaded = insn.split_once("# ")?.1.split_whitespace().next()?;
    Some((addr, u64::from_str_radix(loaded, 16).ok()?))
}

/// An instruction after which the next one may run without it: a call, a
/// jump or a return, direct or not.
fn transfers_control(line: &str) -> bool {
    let Some((_, insn)) = line.trim_start().split_once(":\t") else {
        return false;
    };
    let op = insn
        .split_whitespace()
        .find(|w| !matches!(*w, "bnd" | "notrack"));
    op.is_some_and(|op| {
        op.starts_with("call")
            || op.starts_with('j')
            || op.starts_with("ret")
            || matches!(op, "ud2" | "int3" | "hlt")
    })
}

/// `0000000000012340 <name>:`
fn function_header(line: &str) -> Option<(u64, String)> {
    let (addr, rest) = line.split_once(" <")?;
    let name = rest.strip_suffix(">:")?;
    let addr = u64::from_str_radix(addr, 16).ok()?;
    Some((addr, name.to_string()))
}

/// The address and target of a call or jump instruction, and whether it
/// names its target itself: `  12345:\tcall   12390 <name>` does, and
/// `  12345:\tcall   *0x2ff3a(%rip)        # 41f9a8 <...>`, through the
/// GOT, does not.
fn branch(line: &str, slots: &HashMap<u64, u64>) -> Option<(u64, u64, bool)> {
    let (addr, insn) = line.trim_start().split_once(":\t")?;
    let addr = u64::from_str_radix(addr, 16).ok()?;
    let mut words = insn.split_whitespace();
    let mut op = words.next()?;
    if matches!(op, "bnd" | "notrack") {
        op = words.next()?;
    }
    if !(op.starts_with("call") || op.starts_with('j')) {
        return None;
    }
    let operand = words.next()?;
    if let Some(indirect) = operand.strip_prefix('*') {
        if !indirect.ends_with("(%rip)") {
            return None;
        }
        // `# 41f9a8 <...>`: the slot's address.
        let slot = insn.split_once("# ")?.1.split_whitespace().next()?;
        let slot = u64::from_str_radix(slot, 16).ok()?;
        return slots.get(&slot).map(|&t| (addr, t, false));
    }
    Some((addr, u64::from_str_radix(operand, 16).ok()?, true))
}

/// Every pointer that the loader fills in, by the address it is stored at:
/// the binary's `R_X86_64_RELATIVE` relocations. They give the GOT's
/// slots, and the file name of each `core::panic::Location`.
fn relocations(bin: &Path) -> Result<HashMap<u64, u64>, String> {
    let out = Command::new("readelf")
        .args(["-rW"])
        .arg(bin)
        .output()
        .map_err(|e| format!("running readelf (GNU binutils): {e}"))?;
    if !out.status.success() {
        return Err(format!("readelf failed: {}", out.status));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut slots = HashMap::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        if let [offset, _, "R_X86_64_RELATIVE", target] = words[..] {
            if let (Ok(o), Ok(t)) = (
                u64::from_str_radix(offset, 16),
                u64::from_str_radix(target, 16),
            ) {
                slots.insert(o, t);
            }
        }
    }
    Ok(slots)
}

/// The sections of an ELF64 file that hold bytes, to read its statics.
struct Elf {
    data: Vec<u8>,
    /// (address, file offset, size)
    sections: Vec<(u64, u64, u64)>,
}

impl Elf {
    fn read(bin: &Path) -> Result<Elf, String> {
        let data = std::fs::read(bin).map_err(|e| format!("reading {}: {e}", bin.display()))?;
        let bad = || format!("{}: not a little-endian ELF64 file", bin.display());
        if data.get(..6) != Some(b"\x7fELF\x02\x01") {
            return Err(bad());
        }
        let shoff = le(&data, 0x28, 8).ok_or_else(bad)?;
        let shentsize = le(&data, 0x3a, 2).ok_or_else(bad)?;
        let shnum = le(&data, 0x3c, 2).ok_or_else(bad)?;
        let mut sections = Vec::new();
        for i in 0..shnum {
            let h = usize::try_from(shoff + i * shentsize).map_err(|_| bad())?;
            const SHT_NOBITS: u64 = 8;
            let kind = le(&data, h + 4, 4).ok_or_else(bad)?;
            let addr = le(&data, h + 0x10, 8).ok_or_else(bad)?;
            if kind != SHT_NOBITS && addr != 0 {
                let offset = le(&data, h + 0x18, 8).ok_or_else(bad)?;
                let size = le(&data, h + 0x20, 8).ok_or_else(bad)?;
                sections.push((addr, offset, size));
            }
        }
        Ok(Elf { data, sections })
    }

    /// The `n` bytes at address `addr`, if one section holds them all.
    fn at(&self, addr: u64, n: u64) -> Option<&[u8]> {
        let &(start, offset, _) = self
            .sections
            .iter()
            .find(|&&(start, _, size)| start <= addr && addr + n <= start + size)?;
        let from = usize::try_from(offset + (addr - start)).ok()?;
        self.data.get(from..from + usize::try_from(n).ok()?)
    }
}

/// The `n`-byte little-endian number at `at`.
fn le(data: &[u8], at: usize, n: usize) -> Option<u64> {
    let bytes = data.get(at..at + n)?;
    Some(bytes.iter().rev().fold(0, |v, &b| v << 8 | u64::from(b)))
}

/// What the binary's statics say: its bytes and its relocations.
struct Statics {
    elf: Elf,
    slots: HashMap<u64, u64>,
}

impl Statics {
    /// The file and line of the `core::panic::Location` at `addr`, if a
    /// valid one is there: a pointer the loader fills in to the file's
    /// name, the name's length, the line and the column, in that order.
    fn location(&self, addr: u64) -> Option<(String, u32)> {
        let name = *self.slots.get(&addr)?;
        let rest = self.elf.at(addr + 8, 16)?;
        let len = le(rest, 0, 8)?;
        let line = u32::try_from(le(rest, 8, 4)?).ok()?;
        if !(1..=4096).contains(&len) || line == 0 {
            return None;
        }
        let file = std::str::from_utf8(self.elf.at(name, len)?).ok()?;
        file.ends_with(".rs").then(|| (file.to_string(), line))
    }
}

type Places = BTreeMap<Place, BTreeMap<u32, usize>>;

/// The places in our code that call a function that can panic, with the
/// line of each call and how many calls each line has; and the number of
/// calls.
fn find(bin: &Path, code: &Code, statics: &Statics) -> Result<(Places, usize), String> {
    let Code {
        functions,
        calls,
        targets,
    } = code;
    let roots: Vec<u8> = functions
        .iter()
        .map(|f| {
            if f.ours {
                0
            } else {
                root(&f.name).map_or(0, Class::bit)
            }
        })
        .collect();
    // Every class a function of the standard library could lead to, by
    // its calls, before telling its own calls from ours inlined into it.
    let mut reach = roots.clone();
    propagate(functions, calls, &roots, &mut reach, |_| true);
    let candidates: Vec<&Call> = calls.iter().filter(|c| reach[c.to] != 0).collect();
    let chains = locate(bin, candidates.iter().map(|c| c.addr))?;
    // Again, now with only the standard library's own calls.
    let mut exact = roots.clone();
    let has_ours = |c: &Call| chains.get(&c.addr).is_some_and(|ch| !ch.is_empty());
    propagate(functions, calls, &roots, &mut exact, |c| !has_ours(c));
    // The function each line of our code is in, from every frame seen.
    let mut functions_at: HashMap<(&str, u32), &str> = HashMap::new();
    for frame in chains.values().flatten() {
        if frame.line != 0 {
            functions_at.insert((&frame.file, frame.line), &frame.function);
        }
    }
    // The one Location that the calls of each function of the standard
    // library pass, if they pass one and no other. A function that a
    // single place calls can have that place's Location folded into it:
    // with fat LTO, LLVM's IPSCCP turns an argument that every call passes
    // alike into a constant, and since Rust 1.101 `unwrap_failed` has a
    // copy for each error type, which may have one caller. A call to such
    // a copy loads no Location, and its panic reports the copy's.
    let mut passes: Vec<Passes> = vec![Passes::Nothing; functions.len()];
    for c in calls.iter().filter(|c| !functions[c.from].ours) {
        for &(_, addr) in &c.leas {
            if let Some(location) = statics.location(addr) {
                let p = &mut passes[c.from];
                *p = match std::mem::replace(p, Passes::Several) {
                    Passes::Nothing => Passes::One(location),
                    Passes::One(l) if l == location => Passes::One(l),
                    _ => Passes::Several,
                };
            }
        }
    }
    let mut places: Places = BTreeMap::new();
    let mut total = 0;
    for c in candidates {
        let Some(frame) = chains.get(&c.addr).and_then(|ch| ch.first()) else {
            continue;
        };
        // The Location the call passes, if exactly one `lea` loads one,
        // with no jump into the code between that `lea` and the call, names
        // the place the panic would report. It is the one to go by, as
        // LLVM keeps only the common scope of panics it merges: the
        // function they were inlined into, at line 0 or at their line if
        // they shared one.
        let loaded: Vec<(u64, (String, u32))> = c
            .leas
            .iter()
            .filter_map(|&(at, addr)| Some((at, statics.location(addr)?)))
            .collect();
        let location = match (&loaded[..], &passes[c.to]) {
            ([(at, location)], _) if targets.range(at + 1..=c.addr).next().is_none() => {
                Some(location)
            }
            ([], Passes::One(location)) => Some(location),
            _ => None,
        };
        let reported = match location {
            Some((path, line)) => {
                our_file(path).and_then(|file| {
                    // The function another call's frame puts on that line,
                    // or else the call's own, if the line is in its file.
                    let function = match functions_at.get(&(file.as_str(), *line)) {
                        Some(f) => (*f).to_string(),
                        None if file == frame.file => frame.function.clone(),
                        None => return None,
                    };
                    Some((file, *line, function))
                })
            }
            None => None,
        };
        let (file, line, function) =
            reported.unwrap_or_else(|| (frame.file.clone(), frame.line, frame.function.clone()));
        for class in Class::ALL {
            if exact[c.to] & class.bit() == 0 {
                continue;
            }
            total += 1;
            let place = Place {
                class,
                file: file.clone(),
                function: function.clone(),
            };
            *places.entry(place).or_default().entry(line).or_insert(0) += 1;
        }
    }
    Ok((places, total))
}

/// What the calls of one function pass as their `Location`.
#[derive(Clone)]
enum Passes {
    Nothing,
    One((String, u32)),
    Several,
}

/// Mark every function of the standard library with the classes its
/// calls lead to, through calls that `follow` accepts. Our functions and
/// the roots are not marked through: our own calls are reported where
/// they are, and a root is a class of its own.
fn propagate(
    functions: &[Function],
    calls: &[Call],
    roots: &[u8],
    marks: &mut [u8],
    follow: impl Fn(&Call) -> bool,
) {
    let mut callers: Vec<Vec<usize>> = vec![Vec::new(); functions.len()];
    for (i, c) in calls.iter().enumerate() {
        if !functions[c.from].ours && roots[c.from] == 0 && follow(c) {
            callers[c.to].push(i);
        }
    }
    let mut work: Vec<usize> = (0..functions.len()).filter(|&f| marks[f] != 0).collect();
    while let Some(f) = work.pop() {
        for &i in &callers[f] {
            let from = calls[i].from;
            let new = marks[from] | marks[f];
            if new != marks[from] {
                marks[from] = new;
                work.push(from);
            }
        }
    }
}

/// One inlined frame of a call in our code: the function and the file and
/// line in it.
struct Frame {
    file: String,
    line: u32,
    function: String,
}

/// An LLVM tool, such as `llvm-addr2line`: the program that the
/// environment variable `env` names, or the first of `tool` and
/// `tool-NN` (newest first) that runs.
pub(crate) fn llvm_tool(tool: &str, env: &str) -> Result<String, String> {
    if let Ok(p) = std::env::var(env) {
        return Ok(p);
    }
    let names =
        std::iter::once(tool.to_string()).chain((14..=30).rev().map(|v| format!("{tool}-{v}")));
    for name in names {
        let runs = Command::new(&name)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if runs {
            return Ok(name);
        }
    }
    Err(format!(
        "no {tool}: install LLVM (`sudo apt-get install -y llvm` on Ubuntu), or set {env}"
    ))
}

/// Run `llvm-addr2line -i` on `addrs`: for each, its inlined frames in
/// our code, innermost first.
fn locate(
    bin: &Path,
    addrs: impl Iterator<Item = u64>,
) -> Result<HashMap<u64, Vec<Frame>>, String> {
    let program = llvm_tool("llvm-addr2line", "LLVM_ADDR2LINE")?;
    let mut child = Command::new(&program)
        .args(["-i", "-a", "-f", "-C", "-e"])
        .arg(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("running {program}: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("addr2line has no stdin")?;
    let input: String = addrs.map(|a| format!("{a:#x}\n")).collect();
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let out = child
        .wait_with_output()
        .map_err(|e| format!("{program}: {e}"))?;
    writer
        .join()
        .map_err(|_| format!("writing to {program} panicked"))?
        .map_err(|e| format!("writing to {program}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{program} failed: {}", out.status));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut chains = HashMap::new();
    // llvm-addr2line ends each address's frames with an empty line.
    let mut lines = text.lines().filter(|l| !l.is_empty()).peekable();
    while let Some(line) = lines.next() {
        let Some(addr) = line.strip_prefix("0x") else {
            continue;
        };
        let addr = u64::from_str_radix(addr, 16).map_err(|e| format!("{program}: {e}"))?;
        let mut frames = Vec::new();
        // Pairs of (function, file:line), innermost first, up to the next
        // address.
        while let Some(next) = lines.peek() {
            if next.starts_with("0x") {
                break;
            }
            let function = lines.next().unwrap_or_default();
            let location = lines.next().unwrap_or_default();
            let location = location.split(" (discriminator").next().unwrap_or(location);
            let Some((path, line)) = location.rsplit_once(':') else {
                continue;
            };
            if let (Some(file), Ok(line)) = (our_file(path), line.parse::<u32>()) {
                frames.push(Frame {
                    file,
                    line,
                    function: normalize_function(function),
                });
            }
        }
        chains.insert(addr, frames);
    }
    Ok(chains)
}

/// Read the list: `file<TAB>function<TAB>class<TAB>reason`, `#` comments.
fn load_list(root: &Path) -> Result<Vec<Entry>, String> {
    let path = root.join(LIST);
    let text =
        std::fs::read_to_string(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    for (i, line) in text.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let [file, function, class, reason] = fields[..] else {
            return Err(format!(
                "{LIST}:{}: expected four tab-separated fields, got {}",
                i + 1,
                fields.len()
            ));
        };
        let class = Class::parse(class)
            .ok_or_else(|| format!("{LIST}:{}: unknown class {class:?}", i + 1))?;
        if reason.trim().is_empty() {
            return Err(format!("{LIST}:{}: an entry needs a reason", i + 1));
        }
        if !seen.insert((file, function, class)) {
            return Err(format!(
                "{LIST}:{}: a second entry for the same place",
                i + 1
            ));
        }
        entries.push(Entry {
            line: i + 1,
            file: file.to_string(),
            function: function.to_string(),
            class,
        });
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn functions_are_named_by_the_last_segment_of_their_path() {
        assert_eq!(
            normalize_function("pg_ast::ast::Ast::get<pg_ast::pg18::nodes::SelectStmt>"),
            "get"
        );
        assert_eq!(normalize_function("get<pg_parser::slot::Slot>"), "get");
        assert_eq!(
            normalize_function("<pg_ast::list::ListPool>::lappend"),
            "lappend"
        );
        assert_eq!(
            normalize_function(
                "<alloc::vec::Vec<pg_ast::ids::NodeId> as core::clone::Clone>::clone"
            ),
            "clone"
        );
        assert_eq!(
            normalize_function("pg_ast::pg19::children::children_of::h0123456789abcdef"),
            "children_of"
        );
        assert_eq!(normalize_function("core::iter::collect::<i32>"), "collect");
        assert_eq!(normalize_function("{closure#0}"), "{closure#0}");
        assert_eq!(
            normalize_function("pg_parser::driver::parse::{closure#1}"),
            "{closure#1}"
        );
    }

    #[test]
    fn only_the_listed_crates_code_is_ours() {
        assert_eq!(
            our_file("/w/pg_parser/crates/pg-ast/generated/pg19/children.rs").as_deref(),
            Some("crates/pg-ast/generated/pgNN/children.rs")
        );
        assert_eq!(
            our_file("crates/pg-lexer/src/lexer.rs").as_deref(),
            Some("crates/pg-lexer/src/lexer.rs")
        );
        assert_eq!(
            our_file("/w/crates/pg-deparse/src/out.rs").as_deref(),
            Some("crates/pg-deparse/src/out.rs")
        );
        assert_eq!(
            our_file("/w/crates/pg-parser/examples/panic_probe.rs"),
            None
        );
        assert_eq!(our_file("/w/crates/pg-difftest/src/lib.rs"), None);
        assert_eq!(our_file("/rustc/abc/library/core/src/option.rs"), None);
    }

    #[test]
    fn objdump_lines() {
        assert_eq!(
            function_header("0000000000012340 <pg_ast::ast::Ast::get>:"),
            Some((0x12340, "pg_ast::ast::Ast::get".to_string()))
        );
        let slots = HashMap::from([(0x41f9a8, 0x5550)]);
        assert_eq!(
            branch(
                "   12345:\tcall   12390 <core::option::expect_failed>",
                &slots
            ),
            Some((0x12345, 0x12390, true))
        );
        assert_eq!(
            branch(
                "   12345:\tcall   *0x2ff3a(%rip)        # 41f9a8 <_DYNAMIC+0x458>",
                &slots
            ),
            Some((0x12345, 0x5550, false))
        );
        assert_eq!(
            branch("   12345:\tjae    12390 <f+0x10>", &slots),
            Some((0x12345, 0x12390, true))
        );
        assert_eq!(branch("   12345:\tcall   *%rax", &slots), None);
        assert_eq!(branch("   12345:\tmov    %rax,%rbx", &slots), None);
        assert!(transfers_control("   12345:\tcall   *%rax"));
        assert!(transfers_control("   12345:\tnotrack jmp *%rax"));
        assert!(transfers_control("   12345:\tret"));
        assert!(!transfers_control("   12345:\tmov    %rax,%rbx"));
        assert_eq!(
            lea("  112e71:\tlea    0xb0ab8(%rip),%rdx        # 1c3930 <x+0x780>"),
            Some((0x112e71, 0x1c3930))
        );
        assert_eq!(lea("  112e71:\tlea    0xe(%rsp),%rdx"), None);
    }

    #[test]
    fn roots_by_class() {
        assert_eq!(
            root("core::panicking::panic_bounds_check"),
            Some(Class::Panic)
        );
        assert_eq!(root("core::option::expect_failed"), Some(Class::Panic));
        assert_eq!(root("alloc::raw_vec::handle_error"), Some(Class::Alloc));
        assert_eq!(root("alloc::fmt::format::format_inner"), Some(Class::Fmt));
        assert_eq!(root("alloc::vec::Vec<T,A>::push"), None);
        assert!(is_ours(
            "<pg_ast::list::ListPool as core::clone::Clone>::clone"
        ));
        assert!(!is_ours("<alloc::vec::Vec<pg_ast::ids::NodeId>>::push"));
    }
}
