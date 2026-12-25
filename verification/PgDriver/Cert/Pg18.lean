/-
The tables of PostgreSQL 18's gram.y pass the checks.
-/
import PgDriver.Cert.Sound
import PgDriver.Cert.Pg18.Entries
import PgDriver.Cert.Pg18.States
import PgDriver.Cert.Pg18.Rules
open Cert

namespace Pg18.Cert

theorem checked : Checked data tables where
  final := rfl
  last := rfl
  nt := rfl
  ns := rfl
  pactNinf := rfl
  tableNinf := rfl
  yypact := ⟨rfl, rfl, rfl⟩
  yydefact := ⟨rfl, rfl, rfl⟩
  yypgoto := ⟨rfl, rfl, rfl⟩
  yypgoto_eq := rfl
  yydefgoto := ⟨rfl, rfl, rfl⟩
  yydefgoto_eq := rfl
  yytable := ⟨rfl, rfl, rfl⟩
  yycheck := ⟨rfl, rfl, rfl⟩
  yyr1 := ⟨rfl, rfl, rfl⟩
  yyr2 := ⟨rfl, rfl, rfl⟩
  tableNinf_le := by decide
  symbols_le := by decide
  ns_le := by decide
  nr_pos := by decide
  nr_lt := by decide
  last_lt := by decide
  final_lt := by decide
  nn_pos := by decide
  accept := by decide +kernel
  entries := entries_ok
  states := states_ok
  rules := rules_ok

end Pg18.Cert
