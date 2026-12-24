/-
pg-lexer's scanner and filter, and what is proved of them. The build fails if a
theorem below rests on more than Lean's own three axioms, `sorry` included.
-/
import PgLexer.Proofs.FilterTop
import PgLexer.Proofs.Keywords
import PgLexer.Proofs.Scan

/-! `Lexer::next_token` is `core_yylex` of scan.l. -/

/-- info: 'ScanL.next_token_spec' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in #print axioms ScanL.next_token_spec

/-! `Filter::next_token` is `base_yylex` of parser.c. -/

/-- info: 'ScanL.filter_next_token_spec' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in #print axioms ScanL.filter_next_token_spec

/-! `scan` is the loop over `core_yylex` on a whole text, and ends without a panic
on every text. -/

/-- info: 'ScanL.scan_spec' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in #print axioms ScanL.scan_spec

/-- info: 'ScanL.scan_too_long' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in #print axioms ScanL.scan_too_long

/-- info: 'ScanL.scan_total' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in #print axioms ScanL.scan_total

/-! The token codes that the specification writes as numbers are gram.y's. -/

/-- info: 'ScanL.codes_are_gram_y' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in #print axioms ScanL.codes_are_gram_y
