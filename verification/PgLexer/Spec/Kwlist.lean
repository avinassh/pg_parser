/-
PostgreSQL 18's keywords, read from the vendored files when Lean compiles this
one, and how they are looked up.
-/
module
public import PgLexer.Flex.Kwlist
@[expose] public section

namespace Kwlist

kwlist_file "../../../vendor/postgres/pg18/src/include/parser/kwlist.h"
  "../../../vendor/postgres/pg18/src/backend/parser/gram.y"

/-- A keyword: the bytes of its name, its token's code, the number of its category,
and whether it is a `BARE_LABEL`. -/
abbrev Entry := List Nat × Nat × Nat × Bool

/-- A byte with `A` to `Z` in lower case (kwlookup.c L74-L75). -/
def fold (b : Nat) : Nat := if 65 ≤ b ∧ b ≤ 90 then b + 32 else b

/-- `ScanKeywordLookup` (kwlookup.c L37-L84), with the entry at the index that it
returns: the keyword that `word` spells, whatever the case of its ASCII letters. -/
@[irreducible]
def lookup (word : List Nat) : Option (Nat × Entry) :=
  (entries.zipIdx.find? fun e => e.1.1 == word.map fold).map fun e => (e.2, e.1)

end Kwlist
