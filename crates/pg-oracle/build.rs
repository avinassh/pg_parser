//! Build script for the vanilla-PostgreSQL oracle.
//!
//! With the `oracle` feature off (the default) this does nothing, so the
//! workspace builds without a C toolchain.
//!
//! TODO(M1), with the `oracle` feature on, following pgtk-oracle's build.rs
//! (docs/design.md, "The oracle"):
//! 1. Read the pin for the active version feature from `../../pins.tsv`.
//! 2. Run `scripts/build-pg.sh <tag> <commit>`: it exports that commit of
//!    PostgreSQL into a machine-wide cache
//!    (`~/.cache/turso-pg-parser/postgres/<tag>-<commit>`), configures it and
//!    generates `gram.c`/`scan.c` and the node support files **with the
//!    pinned Bison 3.8.2** (decision D15), so depth thresholds match ours.
//! 3. Compile with `cc` about 30 backend files (parser, nodes, mmgr, common,
//!    a few utils), plus `csrc/pgo_elog_stub.c`, `csrc/oracle.c` and, for
//!    recognizer mode, a second `gram.c` built with `csrc/yacc-noact.c`.
//! 4. Emit `cargo:rustc-link-lib=static=pgoracle` and `rerun-if-changed`
//!    for csrc/, scripts/ and pins.tsv.
//!
//! Never link libpg_query or apply any patch: the oracle must be the
//! PostgreSQL that users run.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=csrc");
    println!("cargo:rerun-if-changed=scripts/build-pg.sh");
    println!("cargo:rerun-if-changed=../../pins.tsv");
    if std::env::var_os("CARGO_FEATURE_ORACLE").is_some() {
        panic!("pg-oracle: the `oracle` feature is not implemented yet (TODO(M1), see build.rs)");
    }
}
