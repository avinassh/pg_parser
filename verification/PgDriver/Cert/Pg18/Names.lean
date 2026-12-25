/-
The certificate for PostgreSQL 18 has gram.y's rules and its tokens, by their names in gram.y.
-/
import PgDriver.Cert.Names
import PgDriver.Cert.Pg18.Data
import PgDriver.Spec.Tables
import PgDriver.Spec.Grammar

namespace Pg18.Cert
open _root_.Cert

set_option maxRecDepth 100000

kernel_rfl rules_named : rulesFrom names data.rules 3434 2 = Pg18.rules

kernel_rfl characters_named :
  kindNames names YYTRANSLATE.packed 258 0 = codeNames token YYTRANSLATE.packed 258 0

kernel_rfl tokens_named :
  kindNames names YYTRANSLATE.packed 522 258 = (Kwlist.tokens ++ ["UMINUS"]).map some

theorem named : Named data tables Pg18.rules Pg18.start Pg18.token names.get := by
  refine .of (m := 258) (k := 522) rfl rules_named ⟨543, by rfl, by decide, by rfl⟩ ⟨rfl, rfl, rfl⟩ rfl
    (by decide) characters_named tokens_named (fun i => ?_) (by decide +kernel)
  rw [token, ite_eq_right (by omega), ite_eq_right (by omega), ite_eq_left (by omega)]
  congr 1; omega

end Pg18.Cert
