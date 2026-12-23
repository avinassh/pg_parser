//! Build script for the vanilla-PostgreSQL oracle (decisions D2, D15, D27).
//!
//! With the `oracle` feature off (the default) this does nothing, so the
//! workspace builds without a C toolchain. With it on:
//!
//! 1. Read the pin for the active version feature from `pins.tsv`.
//! 2. Run `scripts/build-pg.sh <tag> <commit>`. It fetches that commit of
//!    PostgreSQL, unpatched, and builds it with Bison 3.8.2 into a cache that
//!    all checkouts share: `~/.cache/turso-pg-parser/postgres/<tag>-<commit>`.
//!    That takes a few minutes, once per pin.
//! 3. Ask the built tree's `Makefile.global` for its compiler and flags
//!    (`csrc/flags.mk`), so the files below compile as PostgreSQL's did.
//! 4. Generate the action-free parser from gram.y with `csrc/yacc-noact.c`,
//!    and copy [`EXTRACTED`] out of the pinned sources.
//! 5. Compile `csrc/oracle.c`, `csrc/backend_stubs.c` and the generated
//!    files.
//! 6. Archive them with PostgreSQL's own objects ([`BACKEND_OBJECTS`] and
//!    the members of [`SRV_LIBRARIES`]) into `libpgoracle.a`. Link a small C
//!    program against it, so an unresolved reference fails here with the
//!    linker's list, not in the first test binary. Then tell cargo to link
//!    it.
//!
//! Never link libpg_query or apply a patch: the oracle has to be the
//! PostgreSQL that users run.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// PostgreSQL's own objects in the oracle, relative to the built tree's
/// `src/backend`: everything `raw_parser`, the two scanner entry points and
/// `nodeToStringWithLocations` reach, including the real error machinery
/// (elog.c), encoding checks (mbutils.c) and stack check (stack_depth.c).
/// `csrc/backend_stubs.c` covers what these reference but a parse never
/// reaches.
const BACKEND_OBJECTS: &[&str] = &[
    "parser/gram.o",
    "parser/parser.o",
    "parser/scan.o",
    "parser/scansup.o",
    "nodes/bitmapset.o",
    "nodes/copyfuncs.o",
    "nodes/equalfuncs.o",
    "nodes/list.o",
    "nodes/makefuncs.o",
    "nodes/nodeFuncs.o",
    "nodes/outfuncs.o",
    "nodes/value.o",
    "utils/adt/datum.o",
    "utils/adt/expandeddatum.o",
    "utils/adt/numutils.o",
    "utils/error/assert.o",
    "utils/error/elog.o",
    "utils/init/globals.o",
    "utils/mb/mbutils.o",
    "utils/mb/wstrncmp.o",
    "utils/misc/stack_depth.o",
    "utils/mmgr/alignedalloc.o",
    "utils/mmgr/aset.o",
    "utils/mmgr/bump.o",
    "utils/mmgr/generation.o",
    "utils/mmgr/mcxt.o",
    "utils/mmgr/slab.o",
];

/// The backend builds of src/common and src/port. All members go into the
/// archive; the linker takes only those something references.
const SRV_LIBRARIES: &[&str] = &["src/common/libpgcommon_srv.a", "src/port/libpgport_srv.a"];

/// Functions gram.y's actions call whose files cannot be linked, because
/// the rest of each file reaches the catalog. They are copied verbatim from
/// the pinned source rather than rewritten. The headers are what the copies
/// need.
const EXTRACTED: &[(&str, &str)] = &[
    // gram.y L19356, L19396: "improper qualified name (too many dotted names)"
    ("src/backend/catalog/namespace.c", "NameListToString"),
    // gram.y L3166, L3175: FOR VALUES WITH (MODULUS m, REMAINDER r)
    ("src/backend/commands/define.c", "defGetInt32"),
];
const EXTRACTED_INCLUDES: &[&str] = &[
    "postgres.h",
    "catalog/namespace.h",
    "commands/defrem.h",
    "lib/stringinfo.h",
    "nodes/parsenodes.h",
    "nodes/value.h",
];

/// Environment variables Cargo sets for build scripts that PostgreSQL's
/// makefiles would read: Makefile.global appends `$(PROFILE)` and `$(COPT)`
/// to CFLAGS, and MAKEFLAGS may carry the jobserver of a make that called
/// cargo.
const MAKE_ENV_REMOVE: &[&str] = &[
    "PROFILE",
    "COPT",
    "CUSTOM_COPT",
    "MAKEFLAGS",
    "MFLAGS",
    "MAKELEVEL",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=csrc");
    println!("cargo:rerun-if-changed=scripts/build-pg.sh");
    println!("cargo:rerun-if-changed=../../pins.tsv");
    println!("cargo:rerun-if-env-changed=TURSO_PG_PARSER_CACHE");
    if env::var_os("CARGO_FEATURE_ORACLE").is_none() {
        return;
    }

    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let csrc = manifest.join("csrc");

    let (tag, commit) = read_pin(&manifest.join("../../pins.tsv"), active_version());
    let tree = build_postgres(&manifest, &tag, &commit);
    // A rebuilt or deleted cache must rebuild the archive.
    println!("cargo:rerun-if-changed={}", tree.join(".done").display());
    let flags = Flags::read(&csrc, &tree);

    // The action-free parser, generated next to its own gram.h so that its
    // include guard is gram.h's (YY_BASE_YY_GRAM_H_INCLUDED).
    let noact = out.join("noact");
    recreate_dir(&noact);
    let mut bison = Command::new(&flags.bison);
    bison
        .current_dir(&noact)
        .args(&flags.bisonflags)
        .args(["-d", "-o", "gram.c"])
        .arg(format!(
            "--skeleton={}",
            csrc.join("yacc-noact.c").display()
        ))
        .arg(tree.join("src/backend/parser/gram.y"));
    run(&mut bison);
    let gram_y = read(&tree.join("src/backend/parser/gram.y"));
    let (_, base_yyerror) = extract_function(&gram_y, "base_yyerror")
        .unwrap_or_else(|e| panic!("pg-oracle: gram.y: {e}"));
    write(
        &noact.join("pgo_noact.c"),
        &format!(
            "/* Generated by pg-oracle's build.rs: gram.y's automaton without actions\n \
             * (csrc/yacc-noact.c), then base_yyerror from gram.y's epilogue. */\n\
             #include \"gram.c\"\n\n{base_yyerror}"
        ),
    );

    let mut extracted = format!(
        "/*\n * Generated by pg-oracle's build.rs from PostgreSQL {tag} ({commit}):\n \
         * functions gram.y's actions call, copied verbatim because the files\n \
         * they live in cannot be linked (csrc/backend_stubs.c).\n */\n"
    );
    for include in EXTRACTED_INCLUDES {
        extracted.push_str(&format!("#include \"{include}\"\n"));
    }
    for (file, name) in EXTRACTED {
        let path = tree.join(file);
        let source = read(&path);
        let (line, body) =
            extract_function(&source, name).unwrap_or_else(|e| panic!("pg-oracle: {file}: {e}"));
        // The copy keeps its own file and lines, for __FILE__ and __LINE__
        // in its errors, which name their site by them, and for gcov.
        let quoted = path
            .display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        extracted.push_str(&format!(
            "\n/* {file} */\n#line {line} \"{quoted}\"\n{body}"
        ));
    }
    write(&out.join("pgo_extracted.c"), &extracted);

    let pin_define = format!("-DPGO_PIN=\"{tag} {commit}\"");
    let parser_dir = format!("-I{}", tree.join("src/backend/parser").display());
    let csrc_dir = format!("-I{}", csrc.display());
    let mut objects = vec![
        flags.compile(
            &csrc.join("oracle.c"),
            &out.join("pgo_oracle.o"),
            &[&pin_define, &csrc_dir, &parser_dir],
        ),
        flags.compile(
            &csrc.join("backend_stubs.c"),
            &out.join("pgo_backend_stubs.o"),
            &[],
        ),
        flags.compile(
            &out.join("pgo_extracted.c"),
            &out.join("pgo_extracted.o"),
            &[],
        ),
        flags.compile(
            &noact.join("pgo_noact.c"),
            &out.join("pgo_noact.o"),
            &[
                "-Dbase_yyparse=pgo_noact_yyparse",
                "-Wno-unused-function",
                &parser_dir,
            ],
        ),
    ];
    for object in BACKEND_OBJECTS {
        objects.push(tree.join("src/backend").join(object));
    }
    for library in SRV_LIBRARIES {
        let name = Path::new(library).file_stem().unwrap().to_str().unwrap();
        let dir = out.join("members").join(name);
        recreate_dir(&dir);
        run(Command::new(&flags.ar)
            .current_dir(&dir)
            .arg("x")
            .arg(tree.join(library)));
        let mut members: Vec<PathBuf> = fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("pg-oracle: {}: {e}", dir.display()))
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "o"))
            .collect();
        members.sort();
        objects.extend(members);
    }
    // `ar` keys members by file name, so two objects with one name would
    // silently become one.
    let mut names: Vec<_> = objects.iter().map(|o| o.file_name().unwrap()).collect();
    names.sort();
    if let Some(dup) = names.windows(2).find(|pair| pair[0] == pair[1]) {
        panic!("pg-oracle: two objects named {:?} in libpgoracle.a", dup[0]);
    }

    let archive = out.join("libpgoracle.a");
    let _ = fs::remove_file(&archive);
    run(Command::new(&flags.ar)
        .arg("crs")
        .arg(&archive)
        .args(&objects));
    link_check(&flags, &csrc, &out);

    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=pgoracle");
    for lib in flags.system_libs() {
        println!("cargo:rustc-link-lib={lib}");
    }
}

/// The PostgreSQL major selected by the crate's version feature: exactly
/// one (decisions D4 and D68).
fn active_version() -> &'static str {
    let on: Vec<&'static str> = ["pg18", "pg19"]
        .into_iter()
        .filter(|f| env::var_os(format!("CARGO_FEATURE_{}", f.to_uppercase())).is_some())
        .collect();
    match on[..] {
        [one] => one,
        [] => panic!("pg-oracle: enable a PostgreSQL version feature (pg18 or pg19)"),
        _ => panic!("pg-oracle: features {on:?} are all on; a build targets one major"),
    }
}

/// `(tag, commit)` of `version`'s line in pins.tsv.
fn read_pin(pins: &Path, version: &str) -> (String, String) {
    for line in read(pins).lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() >= 3 && fields[0] == version {
            return (fields[1].to_owned(), fields[2].to_owned());
        }
    }
    panic!("pg-oracle: no {version} line in {}", pins.display())
}

/// Runs scripts/build-pg.sh, which prints the built tree's path last.
fn build_postgres(manifest: &Path, tag: &str, commit: &str) -> PathBuf {
    let script = manifest.join("scripts/build-pg.sh");
    let output = Command::new("bash")
        .arg(&script)
        .arg(tag)
        .arg(commit)
        .stderr(Stdio::inherit())
        .output()
        .unwrap_or_else(|e| panic!("pg-oracle: cannot run {}: {e}", script.display()));
    if !output.status.success() {
        panic!(
            "pg-oracle: {} failed ({}); its messages are above",
            script.display(),
            output.status
        );
    }
    let stdout = String::from_utf8(output.stdout).expect("build-pg.sh printed non-UTF-8");
    let tree = PathBuf::from(stdout.lines().last().unwrap_or_default());
    if !tree.join(".done").exists() {
        panic!("pg-oracle: build-pg.sh printed {tree:?}, which is not a finished build");
    }
    tree
}

/// The compiler, flags and tools PostgreSQL's configure chose.
struct Flags {
    cc: String,
    cflags: Vec<String>,
    cppflags: Vec<String>,
    bison: String,
    bisonflags: Vec<String>,
    ar: String,
    libs: Vec<String>,
}

impl Flags {
    fn read(csrc: &Path, tree: &Path) -> Flags {
        let mut make = Command::new("make");
        make.args(["-s", "--no-print-directory", "-f"])
            .arg(csrc.join("flags.mk"))
            .arg(format!("top_builddir={}", tree.display()))
            .arg("pgo-flags");
        for var in MAKE_ENV_REMOVE {
            make.env_remove(var);
        }
        let text = run(&mut make);
        let get = |name: &str| -> String {
            text.lines()
                .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
                .unwrap_or_else(|| panic!("pg-oracle: flags.mk printed no {name}"))
                .trim()
                .to_owned()
        };
        let words = |name: &str| get(name).split_whitespace().map(str::to_owned).collect();
        Flags {
            cc: get("CC"),
            cflags: words("CFLAGS"),
            cppflags: words("CPPFLAGS"),
            bison: get("BISON"),
            bisonflags: words("BISONFLAGS"),
            ar: get("AR"),
            libs: words("LIBS"),
        }
    }

    /// Compiles `src` to `obj` as PostgreSQL compiles its own files, with
    /// `extra` before PostgreSQL's include paths. Compiler warnings become
    /// cargo warnings.
    fn compile(&self, src: &Path, obj: &Path, extra: &[&str]) -> PathBuf {
        let output = Command::new(&self.cc)
            .args(&self.cflags)
            .args(extra)
            .args(&self.cppflags)
            .arg("-c")
            .arg(src)
            .arg("-o")
            .arg(obj)
            .output()
            .unwrap_or_else(|e| panic!("pg-oracle: cannot run {}: {e}", self.cc));
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() {
            panic!("pg-oracle: compiling {} failed:\n{stderr}", src.display());
        }
        for line in stderr.lines() {
            println!("cargo:warning={line}");
        }
        obj.to_owned()
    }

    /// System libraries from configure's LIBS; libpgcommon and libpgport
    /// are in the archive already.
    fn system_libs(&self) -> Vec<String> {
        self.libs
            .iter()
            .filter_map(|flag| flag.strip_prefix("-l"))
            .filter(|lib| *lib != "pgcommon" && *lib != "pgport")
            .map(str::to_owned)
            .collect()
    }
}

/// Links a C program that references every entry point against the archive.
fn link_check(flags: &Flags, csrc: &Path, out: &Path) {
    let src = out.join("pgo_link_check.c");
    write(
        &src,
        "/* Generated by pg-oracle's build.rs: references every entry point so the\n \
         * link fails on any unresolved reference in what they pull in. */\n\
         #include <stdio.h>\n#include \"oracle.h\"\n\n\
         int\nmain(void)\n{\n\
         \tprintf(\"%p %p %p %p %p %p %p %p %p %p %p\\n\", (void *) pgo_init, (void *) pgo_parse,\n\
         \t\t   (void *) pgo_free_parse, (void *) pgo_lex, (void *) pgo_free_lex,\n\
         \t\t   (void *) pgo_recognize, (void *) pgo_free_message, (void *) pgo_bench,\n\
         \t\t   (void *) pgo_bench_memory, (void *) pgo_pin, (void *) pgo_max_stack_depth);\n\
         \treturn 0;\n}\n",
    );
    let mut cc = Command::new(&flags.cc);
    cc.arg(format!("-I{}", csrc.display()))
        .arg(&src)
        .arg("-o")
        .arg(out.join("pgo_link_check"))
        .arg(format!("-L{}", out.display()))
        .arg("-lpgoracle")
        .args(flags.system_libs().iter().map(|lib| format!("-l{lib}")))
        .arg("-lpthread");
    let output = cc
        .output()
        .unwrap_or_else(|e| panic!("pg-oracle: cannot run {}: {e}", flags.cc));
    if !output.status.success() {
        panic!(
            "pg-oracle: libpgoracle.a does not link. Each undefined reference below needs\n\
             a decision: link PostgreSQL's file (BACKEND_OBJECTS in build.rs) or stand in for\n\
             it in csrc/backend_stubs.c, saying why a parse never reaches it.\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

/// Copies one function definition out of PostgreSQL C source, with the
/// line it starts on, from 1. pgindent puts the return type on its own
/// line, the function name at the start of the next, and the closing brace
/// alone in column 0; a declaration ends in `;` instead.
fn extract_function(source: &str, name: &str) -> Result<(usize, String), String> {
    let lines: Vec<&str> = source.lines().collect();
    let starts: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| {
            line.strip_prefix(name)
                .is_some_and(|rest| rest.starts_with('('))
                && !line.trim_end().ends_with(';')
        })
        .map(|(i, _)| i)
        .collect();
    let [start] = starts[..] else {
        return Err(format!(
            "expected one definition of {name}, found {}",
            starts.len()
        ));
    };
    let return_type = start
        .checked_sub(1)
        .map(|i| lines[i])
        .filter(|line| !line.trim().is_empty() && !line.trim_end().ends_with([';', '}', ')']))
        .ok_or_else(|| format!("{name}: no return type on the line before it"))?;
    let len = lines[start..]
        .iter()
        .position(|line| *line == "}")
        .ok_or_else(|| format!("{name}: no closing brace in column 0"))?;
    if !lines[start..start + len].contains(&"{") {
        return Err(format!("{name}: no opening brace in column 0"));
    }
    let mut body = String::from(return_type);
    for line in &lines[start..=start + len] {
        body.push('\n');
        body.push_str(line);
    }
    body.push('\n');
    Ok((start, body))
}

/// Runs `cmd`, returning its stdout, or panics with its stderr.
fn run(cmd: &mut Command) -> String {
    let output = cmd
        .output()
        .unwrap_or_else(|e| panic!("pg-oracle: cannot run {cmd:?}: {e}"));
    if !output.status.success() {
        panic!(
            "pg-oracle: {cmd:?} failed ({}):\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("pg-oracle: {}: {e}", path.display()))
}

fn write(path: &Path, text: &str) {
    fs::write(path, text).unwrap_or_else(|e| panic!("pg-oracle: {}: {e}", path.display()));
}

fn recreate_dir(dir: &Path) {
    let _ = fs::remove_dir_all(dir);
    fs::create_dir_all(dir).unwrap_or_else(|e| panic!("pg-oracle: {}: {e}", dir.display()));
}
