/-
`Lexer::new`: the scanner starts at the first byte of the input up to its first
NUL, which is what `scanner_init` copies.
-/
import PgLexer.Proofs.Machine
import PgLexer.Spec.Scan
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL

/-- Not a NUL. -/
def nonNul (b : U8) : Bool := b != 0#u8

theorem take_span (l : List U8) : l.take (span nonNul l) = cstring l := by
  induction l with
  | nil => rfl
  | cons b l ih =>
    rw [span_cons, cstring, List.takeWhile_cons]
    by_cases h : nonNul b = true
    · rw [ite_eq_left h, List.take_succ_cons, ih]
      simp only [nonNul] at h
      rw [ite_eq_left h]; rfl
    · rw [ite_eq_right h]
      simp only [nonNul] at h
      rw [ite_eq_right h]; rfl

theorem cstring_length (l : List U8) : (cstring l).length = span nonNul l := by
  rw [← take_span, List.length_take, Nat.min_eq_left (span_le ..)]

theorem noNul_cstring (l : List U8) : NoNul (cstring l) := by
  intro b hb
  simpa using List.all_eq_true.1 List.all_takeWhile b hb

/-! ### `find_nul` -/

/-- `first_nul`: the first NUL at or after `pos`. -/
theorem first_nul_loop_spec (s : Slice U8) (pos : Usize) (h : pos.val ≤ s.val.length) :
    lexer.first_nul_loop pos s ⦃ o =>
      let e := pos.val + span nonNul (s.val.drop pos.val)
      match o with
      | some r => r.val = e ∧ e < s.val.length
      | none => e = s.val.length ⦄ := by
  rw [lexer.first_nul_loop.eq_def, get_eq, bind_ok]
  by_cases hlt : pos.val < s.val.length
  · rw [getElem?_eq_byteAt hlt, span_drop hlt]
    dsimp only
    split
    · next hb =>
      rw [hb]
      exact (WP.spec_ok _).2 ⟨by simp [nonNul], by simpa [nonNul] using hlt⟩
    · next hb =>
      step as ⟨pos1, hpos1⟩
      refine WP.spec_mono (first_nul_loop_spec s pos1 (by omega)) fun o ho => ?_
      have hb' : nonNul (byteAt s.val pos.val) = true := by simpa [nonNul] using hb
      rw [ite_eq_left hb']
      dsimp only at ho ⊢
      rw [hpos1] at ho
      split at ho <;> omega
  · rw [List.getElem?_eq_none (by omega), span_drop_of_le (by omega)]
    exact (WP.spec_ok _).2 (by dsimp only; omega)
termination_by s.val.length - pos.val
decreasing_by scalar_decr_tac

/-- `has_nul`: is there a NUL among the bytes that are left? -/
theorem has_nul_loop_spec (it : core.slice.iter.Iter U8) (nul : Bool)
    (h : it.i ≤ it.slice.val.length) :
    lexer.has_nul_loop it nul
      ⦃ r => r = false → nul = false ∧
        it.i + span nonNul (it.slice.val.drop it.i) = it.slice.val.length ⦄ := by
  rw [lexer.has_nul_loop.eq_def]
  simp only [core.slice.iter.IteratorSliceIter.next]
  by_cases hlt : it.i < it.slice.val.length
  · have hlt' : it.i < it.slice.len := by simpa using hlt
    rw [dite_eq_left hlt', bind_ok]
    refine WP.spec_mono (has_nul_loop_spec _ _ (by simpa using hlt)) fun r hr h0 => ?_
    obtain ⟨h1, h2⟩ := hr h0
    simp only [Bool.or_eq_false_iff, decide_eq_false_iff_not] at h1
    refine ⟨h1.1, ?_⟩
    dsimp only at h2
    have hb : nonNul (byteAt it.slice.val it.i) = true := by
      have h3 : ¬ it.slice.val[it.i] = 0#u8 := h1.2
      rw [byteAt_of_lt hlt, nonNul, bne_iff_ne]
      exact h3
    rw [span_drop hlt, ite_eq_left hb]; omega
  · have hlt' : ¬ it.i < it.slice.len := by simpa using hlt
    rw [dite_eq_right hlt', bind_ok]
    refine (WP.spec_ok _).2 fun h0 => ⟨h0, ?_⟩
    rw [span_drop_of_le (by omega)]; omega
termination_by it.slice.val.length - it.i

/-- A run of bytes that are no NULs, in two parts. -/
theorem span_nonNul_add {l : List U8} {i n : Nat} (hn : i + n ≤ l.length)
    (h : span nonNul ((l.drop i).take n) = n) :
    i + span nonNul (l.drop i) = i + n + span nonNul (l.drop (i + n)) := by
  induction n generalizing i with
  | zero => rfl
  | succ n ih =>
    rw [drop_eq_cons (by omega), List.take_succ_cons, span_cons] at h
    split at h
    · next hb =>
      rw [span_drop (by omega), ite_eq_left hb]
      have := ih (i := i + 1) (by omega) (by omega)
      rw [show i + 1 + n = i + (n + 1) by omega] at this
      omega
    · omega

/-- `find_nul`'s loop skips chunks that have no NUL. -/
theorem find_nul_loop_spec (s : Slice U8) (start : Usize) (h : start.val ≤ s.val.length)
    (hs : s.val.length + 64 ≤ Usize.max) :
    lexer.find_nul_loop s start ⦃ r => r.val ≤ s.val.length ∧
      start.val + span nonNul (s.val.drop start.val) =
        r.val + span nonNul (s.val.drop r.val) ⦄ := by
  rw [lexer.find_nul_loop.eq_def]
  have hc : lexer.find_nul.CHUNK.val = 64 := by unfold lexer.find_nul.CHUNK; rfl
  step as ⟨e, he⟩
  simp only [core.slice.Slice.get, core.slice.index.SliceIndexRangeUsizeSlice.get]
  split
  · next hle =>
    obtain ⟨h1, h2⟩ := hle
    rw [bind_ok]
    dsimp only
    have hchunk : s.val.slice start.val e.val = (s.val.drop start.val).take 64 := by
      rw [List.slice, show e.val - start.val = 64 by omega]
    simp only [lexer.has_nul,
      SharedSlice.Insts.CoreIterTraitsCollectIntoIteratorSharedIter.into_iter, bind_ok]
    refine WP.spec_bind (has_nul_loop_spec _ false (Nat.zero_le _)) fun b hb => ?_
    split
    · exact (WP.spec_ok _).2 ⟨h, rfl⟩
    · next hnul =>
      obtain ⟨-, h3⟩ := hb (by simpa using hnul)
      simp only [Slice.from_val, hchunk, List.drop_zero, Nat.zero_add, List.length_take,
        List.length_drop] at h3
      have h4 : e.val ≤ s.val.length := h2
      have h5 : start.val < e.val := by omega
      refine WP.spec_mono (find_nul_loop_spec s e h4 hs) fun r hr => ?_
      refine ⟨hr.1, ?_⟩
      rw [← hr.2, he, hc]
      exact span_nonNul_add (by omega) (by omega)
  · rw [bind_ok]
    exact (WP.spec_ok _).2 ⟨h, rfl⟩
termination_by s.val.length - start.val
decreasing_by scalar_decr_tac

/-- `find_nul` gives the offset of the first NUL. -/
theorem find_nul_spec (s : Slice U8) (hs : s.val.length + 64 ≤ Usize.max) :
    lexer.find_nul s ⦃ o =>
      match o with
      | some r => r.val = span nonNul s.val ∧ span nonNul s.val < s.val.length
      | none => span nonNul s.val = s.val.length ⦄ := by
  unfold lexer.find_nul lexer.first_nul
  refine WP.spec_bind (find_nul_loop_spec s 0#usize (Nat.zero_le _) hs) fun start h => ?_
  obtain ⟨h1, h2⟩ := h
  refine WP.spec_mono (first_nul_loop_spec s start h1) fun o ho => ?_
  dsimp only at ho
  rw [← h2, show (0#usize).val = 0 from rfl, List.drop_zero, Nat.zero_add] at ho
  exact ho

/-! ### `Lexer::new` -/

/-- A Rust object is no larger than `isize::MAX`, so an offset can go a chunk past
the end of a text. -/
def Fits (s : List U8) : Prop := s.length + 64 ≤ Usize.max

/-- `Lexer::new` takes the text up to the first NUL. -/
theorem new_spec (src : Str) (cfg : config.LexConfig) (hs : Fits (strBytes src).val) :
    lexer.Lexer.new src cfg
      ⦃ l => text l = cstring (strBytes src).val ∧ l.pos.val = 0 ∧ l.cfg = cfg ⦄ := by
  unfold lexer.Lexer.new
  rw [as_bytes_eq, bind_ok]
  refine WP.spec_bind (find_nul_spec (strBytes src) hs) fun o ho => ?_
  have hlen : core.str.Str.len src = ok (Slice.len (strBytes src)) := by
    unfold core.str.Str.len; rw [as_bytes_eq, bind_ok]
  rw [hlen, bind_ok, lift_eq, bind_ok]
  obtain ⟨n, hn, h1, h2⟩ : ∃ n, n = core.option.Option.unwrap_or o (strBytes src).len ∧
      n.val = span nonNul (strBytes src).val ∧ Str.isCharBoundary src n.val = true := by
    refine ⟨_, rfl, ?_⟩
    unfold Str.isCharBoundary
    split at ho
    · next r =>
      obtain ⟨h1, h2⟩ := ho
      refine ⟨h1, ?_⟩
      have h3 := byteAt_span (l := (strBytes src).val) (i := 0) (p := nonNul)
        (by simpa using h2)
      simp only [List.drop_zero, Nat.zero_add] at h3
      have h4 : (strBytes src).val[r.val]? = some 0#u8 := by
        rw [h1, getElem?_eq_byteAt h2]
        exact congrArg some (by simpa [nonNul] using h3)
      replace h4 : (Slice.val src)[r.val]? = some 0#u8 := h4
      simp only [core.option.Option.unwrap_or, h4]
      decide
    · next =>
      have h3 : ((strBytes src).len).val = (Slice.val src).length := rfl
      simp only [core.option.Option.unwrap_or, h3]
      refine ⟨ho.symm, ?_⟩
      rw [List.getElem?_eq_none (le_refl _)]
      simp
  rw [← hn]
  simp only [core.str.Str.get, core.ops.range.RangeToUsize.Insts.CoreSliceIndexSliceIndexStrStr.get,
    h2, ite_true, bind_ok, lift_eq, core.option.Option.unwrap_or]
  refine (WP.spec_ok _).2 ⟨?_, rfl, rfl⟩
  simp only [text, strBytes, Slice.from_val]
  rw [h1]; exact take_span _

end ScanL
