/-
pg-parser's LR driver on the tables of PostgreSQL 18's gram.y, and what is proved of them. The
build fails if a theorem below rests on more than Lean's own three axioms, `sorry` included.
-/
import PgDriver.Proofs.Recognize

/-! The tables pass the checks of `Cert/Check.lean`, and the names in their certificate are those
of gram.y's rules and tokens. -/

/-- info: 'Pg18.Cert.checked' depends on axioms: [propext] -/
#guard_msgs in #print axioms Pg18.Cert.checked

/-- info: 'Pg18.Cert.named' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in #print axioms Pg18.Cert.named

/-! `yyparse` on such tables, with any scanner that comes to an end and any actions, does nothing
that C leaves undefined, ends, and accepts only what the grammar derives. -/

/-- info: 'Yacc.yyparse_fine' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in #print axioms Yacc.yyparse_fine

/-! `driver::parse` is `yyparse`, for any tables, scanner and actions that the two share. -/

/-- info: 'Driver.parse_eq' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in #print axioms Driver.parse_eq

/-! `driver::recognize` over `pg_lexer::Filter` is PostgreSQL 18's automaton on the tokens of
`base_yylex`, and ends without a panic on every text. -/

/-- info: 'Driver.recognize_spec' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in #print axioms Driver.recognize_spec

/-- info: 'Driver.recognize_too_long' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in #print axioms Driver.recognize_too_long

/-- info: 'Driver.recognize_total' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in #print axioms Driver.recognize_total

/-! The same with the notices that the driver's reducer has collected. -/

/-- info: 'Driver.parse_recognizer' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in #print axioms Driver.parse_recognizer
