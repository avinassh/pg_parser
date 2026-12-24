/-
The keyword table that `cargo xtask gen-keywords` wrote is kwlist.h, with the codes
of gram.y's tokens, and its hash function gives each keyword its place.
-/
import PgKeywords.Code.Funs
open Aeneas Aeneas.Std Result pg_keywords

namespace PgKeywords

/-- What a row of the Rust table says, in the terms of `Spec/Kwlist.lean`. -/
def row (k : keywords.Keyword) : Kwlist.Entry :=
  ((Slice.val k.name).map (·.val), k.token.val,
    (match k.category with | .Unreserved => 0 | .ColName => 1 | .TypeFuncName => 2 | .Reserved => 3),
    k.bare_label)

/-- The table is kwlist.h. -/
theorem table : keywords.generated.KEYWORDS.val.map row = Kwlist.entries := by
  decide +kernel

/-- A turn of the hash's loop: its two sums, after a byte. -/
def turn (h : Nat × Nat) (b : Nat) : Nat × Nat :=
  ((h.1 * 257 + (b ||| 32)) % 2 ^ 32, (h.2 * 17 + (b ||| 32)) % 2 ^ 32)

/-- The hash table's entry for a sum. -/
def slot (h : Nat) : Int := (keywords.generated.HASH_TABLE.val.map (·.val)).getD (h % 989) 0

/-- What the hash function gives for the bytes `w`. -/
def hash (w : List Nat) : Int :=
  let h := w.foldl turn (0, 0)
  slot h.1 + slot h.2

/-- The hash of each keyword is its place in the table. -/
theorem perfect : ∀ e ∈ Kwlist.entries.zipIdx, hash e.1.1 = e.2 := by
  decide +kernel

/-- No keyword is longer than 17 bytes, and none has a capital letter. -/
theorem names : ∀ e ∈ Kwlist.entries, e.1.length ≤ 17 ∧ e.1.map Kwlist.fold = e.1 := by
  decide +kernel

theorem count : Kwlist.entries.length = 494 := by decide +kernel

theorem mult1 : keywords.generated.HASH_MULT1.val = 257 := by decide +kernel
theorem mult2 : keywords.generated.HASH_MULT2.val = 17 := by decide +kernel
theorem seed1 : keywords.generated.HASH_SEED1.val = 0 := by decide +kernel
theorem seed2 : keywords.generated.HASH_SEED2.val = 0 := by decide +kernel
theorem max_len : keywords.MAX_KEYWORD_LEN.val = 17 := by decide +kernel

end PgKeywords
