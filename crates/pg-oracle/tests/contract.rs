//! What every oracle call can rely on (decisions D22 and D27): the commit the
//! library was built from, the stack depth PostgreSQL checks against, and
//! answers that do not depend on the calling thread.
//!
//! `cargo test -p pg-oracle --features oracle`

#![cfg(feature = "oracle")]

use pg_oracle::{Gucs, ParseVerdict, RawParseMode, max_stack_depth_kb, parse, pin};

fn parse_default(sql: &str) -> ParseVerdict {
    parse(sql, RawParseMode::Default, Gucs::default())
}

/// The build's major, as `pins.tsv` names it.
#[cfg(feature = "pg18")]
const FEATURE: &str = "pg18";
#[cfg(all(feature = "pg19", not(feature = "pg18")))]
const FEATURE: &str = "pg19";

#[test]
fn built_from_the_pin_in_pins_tsv() {
    let pins = include_str!("../../../pins.tsv");
    let line = pins
        .lines()
        .find(|l| l.starts_with(&format!("{FEATURE}\t")))
        .expect("pins.tsv has a line for the build's major");
    let fields: Vec<&str> = line.split('\t').collect();
    assert_eq!(pin(), format!("{} {}", fields[1], fields[2]));
}

#[test]
fn max_stack_depth_is_the_server_default() {
    // The boot value is 100 kB (guc_tables.c L2624-L2638). At startup a
    // server raises it to at most 2048 kB, which it reaches with the usual
    // 8 MB stack rlimit (guc.c L1608-L1633,
    // InitializeGUCOptionsFromEnvironment). The oracle sets 2048 kB.
    assert_eq!(max_stack_depth_kb(), 2048);
}

#[test]
fn the_callers_stack_does_not_change_answers() {
    // Every call runs on the oracle thread, so a caller with a small stack
    // gets the same answers as one with a large stack, including on input
    // deep enough to reach check_stack_depth (see tests/depth.rs).
    let inputs = [
        "SELECT 1; SELECT 2".to_owned(),
        format!("SELECT 1{}", "+1".repeat(1_000_000)),
        format!("SELECT {}1{}", "(".repeat(9_994), ")".repeat(9_994)),
    ];
    let here: Vec<ParseVerdict> = inputs.iter().map(|sql| parse_default(sql)).collect();
    let there = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(move || {
            inputs
                .iter()
                .map(|sql| parse_default(sql))
                .collect::<Vec<_>>()
        })
        .expect("spawn")
        .join()
        .expect("join");
    assert_eq!(here, there);
}

#[test]
fn concurrent_callers_are_served_one_at_a_time() {
    let callers: Vec<_> = (0..8)
        .map(|i| {
            std::thread::spawn(move || {
                let sql = format!("SELECT {i}; SELECT {i} + {i}");
                for _ in 0..50 {
                    match parse_default(&sql) {
                        ParseVerdict::Accept { stmts, .. } => {
                            assert_eq!(stmts, [(0, 8), (10, 0)]);
                        }
                        ParseVerdict::Reject { error, .. } => panic!("{sql:?}: {error:?}"),
                    }
                }
            })
        })
        .collect();
    for caller in callers {
        caller.join().expect("caller");
    }
}
