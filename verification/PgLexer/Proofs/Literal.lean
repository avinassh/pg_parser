/-
`Literal`: the text of a string or a quoted identifier while it is read, which
is scan.l's `literalbuf`. It stays a span of the source for as long as the text
is one there, and moves to the end of the caller's buffer when it no longer is.
-/
import PgLexer.Proofs.Encoding
open Aeneas Aeneas.Std Result pg_lexer Flex

namespace ScanL

/-- `lit` holds `lits`, and `buf` is what the buffer was, `buf0`, and perhaps
the literal after it. -/
structure Holds (src buf0 : List U8) (lit : lexer.Literal) (buf : List U8) (lits : List U8) :
    Prop where
  len : lits.length = lit.len.val
  source : lit.in_buf = false → buf = buf0 ∧ lit.start.val + lit.len.val ≤ src.length ∧
    lits = slice src lit.start.val (lit.start.val + lit.len.val)
  buffer : lit.in_buf = true → buf = buf0 ++ lits ∧ lit.start.val = buf0.length

/-- `Literal::new` -/
theorem Literal.new_spec {src buf0 : List U8} (at_ : Usize) (h : at_.val ≤ src.length) :
    lexer.Literal.new at_ ⦃ lit => Holds src buf0 lit buf0 [] ⦄ := by
  unfold lexer.Literal.new
  rw [WP.spec_ok]
  exact { len := rfl, source := fun _ => ⟨rfl, by simpa using h, by simp [slice]⟩,
          buffer := fun h => by simp at h }

theorem slice_append {l : List U8} {i j k : Nat} (h1 : i ≤ j) (h2 : j ≤ k) :
    slice l i j ++ slice l j k = slice l i k := by
  unfold slice
  rw [show k - i = (j - i) + (k - j) by omega, List.take_add, List.drop_drop]
  congr 3; omega

/-- `Vec::extend_from_slice` of bytes -/
theorem extend_spec (buf : alloc.vec.Vec U8) (s : Slice U8)
    (h : buf.val.length + s.val.length < 2 ^ 32) :
    alloc.vec.Vec.extend_from_slice core.clone.CloneU8 buf s
      ⦃ r => r.val = buf.val ++ s.val ⦄ := by
  sorry

/-- `src.get(from..to).unwrap_or_default()` -/
theorem get_range_eq (s : Slice U8) (i e : Usize) (h1 : i.val ≤ e.val) (h2 : e.val ≤ s.val.length) :
    ∃ r : Slice U8, r.val = slice s.val i.val e.val ∧
      core.slice.Slice.get (core.slice.index.SliceIndexRangeUsizeSlice U8) s
        { start := i, «end» := e } = ok (some r) := by
  sorry

/-- `Literal::spill` -/
theorem Literal.spill_spec {src : Slice U8} {buf0 : List U8} {lit : lexer.Literal}
    {buf : alloc.vec.Vec U8} {lits : List U8} (h : Holds src.val buf0 lit buf.val lits)
    (hroom : buf0.length + lits.length < 2 ^ 32) (hs : src.val.length ≤ 2 ^ 30) :
    lexer.Literal.spill lit src buf ⦃ (lit', buf') =>
      Holds src.val buf0 lit' buf'.val lits ∧ lit'.in_buf = true ⦄ := by
  sorry

end ScanL
