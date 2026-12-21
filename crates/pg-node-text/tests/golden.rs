//! The golden file `tests/golden/<major>/node_text.txt` without the oracle: every
//! expected line, which is the oracle's text for its input, reads into a
//! tree that the writer prints back byte for byte. `oracle_roundtrip.rs`
//! checks the expected lines against the oracle itself.

mod common;

use pg_ast::Ast;
use pg_node_text::{first_difference, list_to_string, read_list};

#[test]
fn every_expected_text_reads_and_writes_back() {
    let (_, cases) = common::read();
    assert!(cases.len() > 60, "{} cases", cases.len());
    for case in &cases {
        let mut ast = Ast::new(&case.input);
        let list = read_list(&mut ast, &case.expected)
            .unwrap_or_else(|e| panic!("line {}: {e}", case.line + 1));
        let again = list_to_string(&ast, list);
        assert_eq!(
            first_difference(&case.expected, &again),
            None,
            "line {}",
            case.line + 1
        );
        assert_eq!(again, case.expected, "line {}", case.line + 1);
    }
}
