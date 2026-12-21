//! Every generated enum against a C compiler's reading of PostgreSQL's own
//! headers: the variants are the C enumerators in declaration order (after
//! the synthetic `Undefined` of an enum that has no enumerator with value
//! 0), and each discriminant is the C value. The view hands these enums to
//! turso, so a value that drifted from C's would be a silent difference
//! from PostgreSQL (`src/view.rs`, "Enums"; decision D53).
//!
//! The names come from a plain reading of the enum blocks; the values from
//! `cc`, which compiles a program printing each enumerator against the
//! include tree of the oracle's build of the pinned commit. That tree has
//! the `pg_config.h` that `configure` writes, which the vendored headers
//! lack; `cargo test -p pg-oracle --features oracle` builds it into
//! `$TURSO_PG_PARSER_CACHE` (by default `~/.cache/turso-pg-parser`).
//! Without that build, or without `cc`, the test prints a note and passes,
//! unless `TURSO_PG_PARSER_REQUIRE_ORACLE` is set, as in CI's oracle job:
//! then it fails, so that a comparison that stopped running is noticed.

use std::path::{Path, PathBuf};
use std::process::Command;

use pg_ast::ENUMS;

/// The build's major, as `pins.tsv` names it.
#[cfg(feature = "pg18")]
const FEATURE: &str = "pg18";
#[cfg(all(feature = "pg19", not(feature = "pg18")))]
const FEATURE: &str = "pg19";

/// `src/include` of the oracle's build of the pinned commit, if built.
fn oracle_include_dir() -> Option<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let pins = std::fs::read_to_string(root.join("pins.tsv")).unwrap();
    let pin: Vec<&str> = pins
        .lines()
        .find(|l| l.starts_with(&format!("{FEATURE}\t")))
        .expect("pins.tsv has the build's major")
        .split('\t')
        .collect();
    // build-pg.sh L33: ${TURSO_PG_PARSER_CACHE:-$HOME/.cache/turso-pg-parser}
    let cache = match std::env::var_os("TURSO_PG_PARSER_CACHE") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME")?).join(".cache/turso-pg-parser"),
    };
    let dir = cache
        .join("postgres")
        .join(format!("{}-{}", pin[1], pin[2]))
        .join("src/include");
    if dir.join("pg_config.h").is_file() {
        Some(dir)
    } else {
        skip(&format!(
            "no {}; not comparing the enums with PostgreSQL's headers \
             (`cargo test -p pg-oracle --features oracle` builds it)",
            dir.join("pg_config.h").display()
        ));
        None
    }
}

/// Prints why the comparison does not run, and fails instead where it
/// must run (`TURSO_PG_PARSER_REQUIRE_ORACLE`, set by CI's oracle job).
fn skip(why: &str) {
    assert!(
        std::env::var_os("TURSO_PG_PARSER_REQUIRE_ORACLE").is_none(),
        "{why}; TURSO_PG_PARSER_REQUIRE_ORACLE is set"
    );
    eprintln!("note: {why}");
}

/// C source without its comments.
fn strip_comments(c: &str) -> String {
    let mut out = String::with_capacity(c.len());
    let mut rest = c;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        out.push(' ');
        rest = match rest[i + 2..].find("*/") {
            Some(j) => &rest[i + 2 + j + 2..],
            None => "",
        };
    }
    out.push_str(rest);
    out.lines()
        .map(|l| l.find("//").map_or(l, |i| &l[..i]))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The enumerator names of `enum name { ... }` in `header`, in order.
fn enumerators(header: &str, name: &str) -> Vec<String> {
    let code = strip_comments(header);
    let tagged = format!("enum {name}");
    let start = code
        .match_indices(&tagged)
        .map(|(i, _)| i + tagged.len())
        .find(|&i| code[i..].trim_start().starts_with('{'))
        .unwrap_or_else(|| panic!("no `enum {name} {{` in its header"));
    let open = start + code[start..].find('{').unwrap();
    let close = open + code[open..].find('}').unwrap();
    code[open + 1..close]
        .split(',')
        .map(|item| item.split('=').next().unwrap().trim().to_owned())
        .filter(|n| !n.is_empty())
        .collect()
}

#[test]
fn enums_have_the_c_enumerators_and_values() {
    let Some(include) = oracle_include_dir() else {
        return;
    };
    if Command::new("cc").arg("--version").output().is_err() {
        skip("no C compiler (`cc`); not comparing the enums with PostgreSQL's headers");
        return;
    }

    // Names, from the headers themselves.
    let mut c_names: Vec<Vec<String>> = Vec::new();
    for e in &ENUMS {
        let header = std::fs::read_to_string(include.join(e.file))
            .unwrap_or_else(|err| panic!("{}: {err}", e.file));
        c_names.push(enumerators(&header, e.c_name));
    }

    // Values, from the compiler. port.h makes printf pg_printf, which only
    // the server links.
    let mut program = String::from(
        "#include \"postgres.h\"\n#include \"nodes/parsenodes.h\"\n#include <stdio.h>\n\
         #undef printf\n\nint\nmain(void)\n{\n",
    );
    for name in c_names.iter().flatten() {
        program.push_str(&format!(
            "\tprintf(\"%s %d\\n\", \"{name}\", (int) {name});\n"
        ));
    }
    program.push_str("\treturn 0;\n}\n");
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("enum_values");
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("enum_values.c");
    let binary = dir.join("enum_values");
    std::fs::write(&source, program).unwrap();
    let cc = Command::new("cc")
        .arg("-I")
        .arg(&include)
        .arg("-o")
        .arg(&binary)
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        cc.status.success(),
        "cc failed on {}:\n{}",
        source.display(),
        String::from_utf8_lossy(&cc.stderr)
    );
    let run = Command::new(&binary).output().unwrap();
    assert!(run.status.success());
    let stdout = String::from_utf8(run.stdout).unwrap();
    let c_values: std::collections::HashMap<&str, i32> = stdout
        .lines()
        .map(|l| {
            let (name, value) = l.split_once(' ').unwrap();
            (name, value.parse().unwrap())
        })
        .collect();

    let mut checked = 0;
    for (e, names) in ENUMS.iter().zip(&c_names) {
        let ours: Vec<&str> = e.enumerators.iter().filter_map(|v| v.c_name).collect();
        assert_eq!(ours, *names, "{}: the C enumerators, in order", e.c_name);
        for v in e.enumerators {
            match v.c_name {
                Some(c) => {
                    assert_eq!(
                        v.value, c_values[c],
                        "{}::{} ({c})",
                        e.rust_name, v.rust_name
                    );
                    checked += 1;
                }
                None => {
                    // makeNode's zero fill, where no enumerator is 0.
                    assert_eq!((v.rust_name, v.value), ("Undefined", 0), "{}", e.c_name);
                    assert!(
                        names.iter().all(|n| c_values[n.as_str()] != 0),
                        "{}: a synthetic Undefined beside a zero enumerator",
                        e.c_name
                    );
                }
            }
        }
    }
    assert_eq!(checked, c_values.len());
    eprintln!(
        "checked {checked} enumerators of {} enums against cc",
        ENUMS.len()
    );
}

#[test]
fn enumerator_lists_read_as_c_declares_them() {
    let header = "typedef enum Foo\n{\n\tFOO_A = 'a', /* a, b */\n\tFOO_B, // c\n\tFOO_C = FOO_A + 2,\n} Foo;\nenum Bar { BAR_X };\n";
    assert_eq!(enumerators(header, "Foo"), ["FOO_A", "FOO_B", "FOO_C"]);
    assert_eq!(enumerators(header, "Bar"), ["BAR_X"]);
}
