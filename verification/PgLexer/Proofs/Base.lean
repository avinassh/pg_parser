/-
What the proofs of every module share: the bytes of the input as a list, and
what the smallest functions of the translated code do.
-/
import PgLexer.Code.Funs
import PgLexer.Flex.Scan
import PgLexer.Spec.ScanL
set_option linter.auxLemma false
open Aeneas Aeneas.Std Result pg_lexer

/-- The byte at `i`, or 0 past the end, as `classes::byte_at` reads it. -/
def byteAt (l : List U8) (i : Nat) : U8 := l.getD i 0#u8

theorem byteAt_of_lt {l : List U8} {i : Nat} (h : i < l.length) : byteAt l i = l[i] := by
  simp [byteAt, h]

theorem byteAt_of_le {l : List U8} {i : Nat} (h : l.length ≤ i) : byteAt l i = 0#u8 := by
  simp [byteAt, h]

/-- What is left of the input at `i`, when a byte is. -/
theorem drop_eq_cons {l : List U8} {i : Nat} (h : i < l.length) :
    l.drop i = byteAt l i :: l.drop (i + 1) := by
  rw [byteAt_of_lt h, List.drop_eq_getElem_cons h]

theorem lt_of_byteAt_ne {l : List U8} {i : Nat} (h : byteAt l i ≠ 0#u8) : i < l.length := by
  by_contra hlt; exact h (byteAt_of_le (by omega))

/-- No byte of the input is a NUL: `Lexer::new` cuts the source at the first. -/
def NoNul (l : List U8) : Prop := ∀ b ∈ l, b ≠ 0#u8

theorem NoNul.byteAt_eq_zero {l : List U8} (h : NoNul l) {i : Nat} :
    byteAt l i = 0#u8 ↔ l.length ≤ i := by
  constructor
  · intro h0
    by_contra hlt
    have hlt : i < l.length := by omega
    exact h _ (List.getElem_mem hlt) (by rw [← byteAt_of_lt hlt]; exact h0)
  · exact byteAt_of_le

theorem NoNul.lt_of_byteAt {l : List U8} (_h : NoNul l) {i : Nat} (hb : byteAt l i ≠ 0#u8) :
    i < l.length := by
  by_contra hlt
  exact hb (byteAt_of_le (by omega))

/-! ### Spans: runs of bytes with a property, as the scanner's loops skip them -/

open Flex (span span_cons span_le)

theorem span_drop {l : List U8} {i : Nat} {p : U8 → Bool} (hlt : i < l.length) :
    span p (l.drop i) = if p (byteAt l i) then span p (l.drop (i + 1)) + 1 else 0 := by
  rw [drop_eq_cons hlt, span_cons]

theorem span_drop_of_le {l : List U8} {i : Nat} {p : U8 → Bool} (h : l.length ≤ i) :
    span p (l.drop i) = 0 := by
  rw [List.drop_eq_nil_of_le h]; rfl

/-- A span ends where the byte has not the property, or at the end. -/
theorem span_drop_eq_zero {l : List U8} {i : Nat} {p : U8 → Bool}
    (h : i < l.length → p (byteAt l i) = false) : span p (l.drop i) = 0 := by
  by_cases hlt : i < l.length
  · rw [span_drop hlt, h hlt]; rfl
  · exact span_drop_of_le (by omega)

theorem add_span_le {l : List U8} {i : Nat} (p : U8 → Bool) (h : i ≤ l.length) :
    i + span p (l.drop i) ≤ l.length := by
  have := span_le p (l.drop i)
  simp only [List.length_drop] at this; omega

/-- The byte after a span has not the property, unless the input ends there. -/
theorem byteAt_span {l : List U8} {i : Nat} {p : U8 → Bool}
    (h : i + span p (l.drop i) < l.length) :
    p (byteAt l (i + span p (l.drop i))) = false := by
  induction hn : l.length - i generalizing i with
  | zero => omega
  | succ n ih =>
    have hlt : i < l.length := by omega
    rw [span_drop hlt] at h ⊢
    by_cases hp : p (byteAt l i) = true
    · simp only [hp, ite_true] at h ⊢
      have := ih (i := i + 1) (by omega) (by omega)
      rwa [show i + (span p (l.drop (i + 1)) + 1) = i + 1 + span p (l.drop (i + 1)) by omega]
    · simp [hp]

/-! ### `Result` -/

@[simp] theorem lift_eq {α} (x : α) : (lift x : Result α) = ok x := rfl

theorem ok_ite {α} (p : Prop) [Decidable p] (a b : α) :
    (if p then ok a else ok b : Result α) = ok (if p then a else b) := by split <;> rfl

theorem ok_of_spec {α} {m : Result α} {p : α → Prop} (h : m ⦃ r => p r ⦄) :
    ∃ r, m = ok r ∧ p r := by
  cases m with
  | ret r => exact ⟨r, rfl, by simpa using h⟩
  | vis => simp at h
  | div => simp at h

/-- A property of every byte, checked on the 256 of them. -/
theorem forall_u8 {P : U8 → Prop} (h : ∀ n < 256, P ⟨BitVec.ofNat 8 n⟩) (c : U8) : P c := by
  obtain ⟨⟨n, hn⟩⟩ := c
  have hn' : n < 256 := hn
  have : (⟨⟨n, hn⟩⟩ : U8) = ⟨BitVec.ofNat 8 n⟩ := by
    congr 1; apply BitVec.eq_of_toNat_eq; simp [Nat.mod_eq_of_lt hn']
  rw [this]; exact h n hn'

/-! ### The standard library's functions -/

theorem get_eq {T : Type} (s : Slice T) (i : Usize) :
    core.slice.Slice.get (core.slice.index.SliceIndexUsizeSlice T) s i = ok s.val[i.val]? := by
  simp [core.slice.Slice.get, core.slice.index.Usize.get]

theorem getElem?_eq_byteAt {l : List U8} {i : Nat} (h : i < l.length) :
    l[i]? = some (byteAt l i) := by
  rw [byteAt_of_lt h]; simp [h]

/-! `?` on an `Option` and on a `Result`. -/

theorem branch_none {T : Type} :
    core.option.Option.Insts.CoreOpsTry_traitTry.branch (none : Option T) = ok (.Break none) := rfl
theorem branch_some {T : Type} (v : T) :
    core.option.Option.Insts.CoreOpsTry_traitTry.branch (some v) = ok (.Continue v) := rfl
theorem from_residual_none {T : Type} :
    core.option.Option.Insts.CoreOpsTry_traitFromResidualOptionNever.from_residual T none =
      ok none := rfl
theorem branch_Ok {T E : Type} (v : T) :
    core.result.Result.Insts.CoreOpsTry.branch (.Ok v : core.result.Result T E) =
      ok (.Continue v) := rfl
theorem branch_Err {T E : Type} (e : E) :
    core.result.Result.Insts.CoreOpsTry.branch (.Err e : core.result.Result T E) =
      ok (.Break (.Err e)) := rfl
theorem from_residual_Err {T E : Type} (e : E) :
    core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual T
      (core.convert.FromSame E) (.Err e) = ok (.Err e) := by
  simp [core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual]

theorem copied_eq {T : Type} (inst : core.marker.Copy T) (o : Option T) :
    core.option.OptionShared0T.copied inst o = ok o := by
  cases o <;> rfl

/-! ### The text between two offsets -/

/-- The text `i..e` of the source. -/
def slice (l : List U8) (i e : Nat) : List U8 := (l.drop i).take (e - i)

theorem slice_length {l : List U8} {i e : Nat} (h : e ≤ l.length) : (slice l i e).length = e - i := by
  simp [slice]; omega

theorem slice_cons {l : List U8} {i e : Nat} (h : i < e) (he : e ≤ l.length) :
    slice l i e = byteAt l i :: slice l (i + 1) e := by
  unfold slice
  rw [drop_eq_cons (by omega), show e - i = (e - (i + 1)) + 1 by omega, List.take_succ_cons]

theorem slice_nil {l : List U8} {i e : Nat} (h : e ≤ i) : slice l i e = [] := by
  simp [slice, Nat.sub_eq_zero_of_le h]

theorem slice_getElem? {l : List U8} {i e k : Nat} (h : i + k < e) (he : e ≤ l.length) :
    (slice l i e)[k]? = some (byteAt l (i + k)) := by
  unfold slice
  rw [List.getElem?_take_of_lt (by omega), List.getElem?_drop, getElem?_eq_byteAt (by omega)]

theorem slice_take {l : List U8} {i e n : Nat} (h : i + n ≤ e) :
    (slice l i e).take n = slice l i (i + n) := by
  unfold slice; rw [List.take_take]; congr 1; omega

theorem val_eq {a : U8} {b : U8} : a.val = b.val ↔ a = b :=
  ⟨fun h => UScalar.eq_of_val_eq h, fun h => by rw [h]⟩

/-! ### `classes::byte_at` -/

theorem byte_at_eq (s : Slice U8) (i : Usize) : classes.byte_at s i = ok (byteAt s.val i.val) := by
  simp only [classes.byte_at, core.slice.Slice.get, core.slice.index.Usize.get, copied_eq]
  simp [byteAt, core.option.Option.unwrap_or, List.getD_eq_getElem?_getD]
  cases s.val[i.val]? <;> rfl

@[step]
theorem byte_at_spec (s : Slice U8) (i : Usize) :
    classes.byte_at s i ⦃ b => b = byteAt s.val i.val ⦄ := by
  simp [byte_at_eq]

/-- Work out the calls that only read: the standard library's small functions,
and those of `classes.rs` whose equations are given. -/
macro "reads" "[" ls:Lean.Parser.Tactic.simpLemma,* "]" : tactic =>
  `(tactic| simp only [get_eq, byte_at_eq, bind_ok, bind_tc_ok, lift_eq, branch_none, branch_some,
    from_residual_none, branch_Ok, branch_Err, from_residual_Err, copied_eq, $ls,*])
