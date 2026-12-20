//! A reused `Parser` allocates nothing per statement once warmed up
//! (decision D19).
//!
//! C parses each statement in a memory context that is reset afterwards, so
//! its per-statement cost is a few bump allocations. The prototype measured
//! arena reuse at about a quarter of parse time. To pass, every buffer a
//! parse touches has to be recycled: the driver stacks, the arena
//! (`Parser::recycle`), and `Cx`'s side vectors for gram.y's private
//! structs (`runtime::gram_private::Buffers`).

#[global_allocator]
static ALLOC: alloc_count::Counting = alloc_count::Counting;

use pg_parser::{ParseOptions, Parser};

const BATCH: &[&str] = &[
    "SELECT a.x, count(*) FROM t a WHERE a.y = 1 GROUP BY a.x",
    "SELECT * FROM t ORDER BY a DESC LIMIT 10 OFFSET 5",
    "INSERT INTO t (a, b) VALUES (1, 'x'), (2, E'y\\n')",
    "UPDATE t SET a = a + 1 WHERE b IN (1, 2, 3) RETURNING *",
    "DELETE FROM t WHERE NOT (a IS NULL OR b BETWEEN 1 AND 2)",
    "CREATE TABLE \"T\" (id int PRIMARY KEY, r int REFERENCES s ON DELETE SET NULL (r))",
    // psprintf("%s.%s", ..) formats in Cx::scratch.
    "SET my.setting = 'on'",
];

#[test]
fn a_reused_parser_does_not_allocate_per_statement() {
    let opts = ParseOptions::default();
    let mut parser = Parser::new();
    let run = |parser: &mut Parser| {
        for sql in BATCH {
            let out = parser.parse(sql, &opts).expect("accepted");
            parser.recycle(out);
        }
    };
    // Warm up: let every buffer reach its peak size.
    run(&mut parser);
    run(&mut parser);
    let ((), allocations) = alloc_count::count(|| run(&mut parser));
    assert_eq!(allocations, 0);
}
