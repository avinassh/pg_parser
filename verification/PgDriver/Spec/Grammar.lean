/-
The rules of PostgreSQL 18's gram.y, read when Lean compiles this file, and the names of its
tokens.
-/
module
public import PgDriver.Bison.Grammar
public import PgLexer.Spec.Kwlist
@[expose] public section

namespace Pg18

bison_rules "../../../vendor/postgres/pg18/src/backend/parser/gram.y"

/-- The symbol that gram.y is to derive: the left-hand side of its first rule, for it has no
`%start`. -/
def start : String := "parse_toplevel"

/-- The name of the token with the code `c`, as Bison numbers them. 0 is the end of the input,
which it calls `$end`; a character's code is its own; the tokens that gram.y declares have the codes
from 258 on, in the order of their declarations. The last one is `UMINUS` (L891), which has no
`%token`, and which only `%prec` uses. -/
def token (c : Int) : Option String :=
  if c = 0 then some "$end"
  else if 0 < c ∧ c < 256 then some (String.ofList ['\'', Char.ofNat c.toNat, '\''])
  else if 258 ≤ c then (Kwlist.tokens ++ ["UMINUS"])[(c - 258).toNat]?
  else none

end Pg18
