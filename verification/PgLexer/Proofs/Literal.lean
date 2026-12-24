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
  max : lits.length ≤ maxLiteral
  source : lit.in_buf = false → buf = buf0 ∧ lit.start.val + lit.len.val ≤ src.length ∧
    lits = slice src lit.start.val (lit.start.val + lit.len.val)
  buffer : lit.in_buf = true → buf = buf0 ++ lits ∧ lit.start.val = buf0.length

/-- The earlier texts stay where they are. -/
theorem Holds.prefix {src buf0 buf lits : List U8} {lit : lexer.Literal}
    (h : Holds src buf0 lit buf lits) : buf0 <+: buf := by
  cases hb : lit.in_buf
  · rw [(h.source hb).1]
  · rw [(h.buffer hb).1]; exact List.prefix_append _ _

/-- `Literal::new` -/
theorem Literal.new_spec {src buf0 : List U8} (at_ : Usize) (h : at_.val ≤ src.length) :
    lexer.Literal.new at_ ⦃ lit => Holds src buf0 lit buf0 [] ⦄ := by
  unfold lexer.Literal.new
  rw [WP.spec_ok]
  exact { len := rfl, max := Nat.zero_le _,
          source := fun _ => ⟨rfl, by simpa using h, by simp [slice]⟩,
          buffer := fun h => by simp at h }

theorem slice_append {l : List U8} {i j k : Nat} (h1 : i ≤ j) (h2 : j ≤ k) :
    slice l i j ++ slice l j k = slice l i k := by
  unfold slice
  rw [show k - i = (j - i) + (k - j) by omega, List.take_add, List.drop_drop]
  congr 3; omega

theorem usize_max : 2 ^ 32 ≤ Usize.max + 1 := by scalar_tac

/-- `Vec::extend_from_slice` of bytes -/
theorem extend_spec (buf : alloc.vec.Vec U8) (s : Slice U8)
    (h : buf.val.length + s.val.length < 2 ^ 32) :
    alloc.vec.Vec.extend_from_slice core.clone.CloneU8 buf s
      ⦃ r => r.val = buf.val ++ s.val ⦄ := by
  unfold alloc.vec.Vec.extend_from_slice
  have hm := usize_max
  rw [dite_eq_left (by
    show buf.val.length + s.val.length ≤ Usize.max
    omega)]
  step with List.clone_spec as ⟨r, hr, hr'⟩
  simp [hr]

/-- `src.get(from..to).unwrap_or_default()` -/
theorem get_range_eq (s : Slice U8) (i e : Usize) (h1 : i.val ≤ e.val) (h2 : e.val ≤ s.val.length) :
    ∃ r : Slice U8, r.val = slice s.val i.val e.val ∧
      core.slice.Slice.get (core.slice.index.SliceIndexRangeUsizeSlice U8) s
        { start := i, «end» := e } = ok (some r) ∧
      core.option.Option.unwrap_or_default (Shared0Slice.Insts.CoreDefaultDefault U8) (some r) =
        ok r := by
  have hp : (s.val.slice i.val e.val).length ≤ Usize.max := by
    have := s.property
    simp only [List.slice, List.length_take, List.length_drop]; omega
  refine ⟨.from (s.val.slice i.val e.val) hp, by simp [slice, List.slice], ?_, rfl⟩
  simp only [core.slice.Slice.get, core.slice.index.SliceIndexRangeUsizeSlice.get]
  rw [ite_eq_left ⟨by scalar_tac, by scalar_tac⟩]

theorem massert_ok {p : Prop} [Decidable p] (h : p) : massert p = ok () := by
  unfold massert; rw [ite_eq_left h]

/-- `Literal::spill` -/
theorem Literal.spill_spec {src : Slice U8} {buf0 : List U8} {lit : lexer.Literal}
    {buf : alloc.vec.Vec U8} {lits : List U8} (h : Holds src.val buf0 lit buf.val lits)
    (hroom : buf0.length + lits.length < 2 ^ 32) :
    lexer.Literal.spill lit src buf ⦃ (lit', buf') =>
      Holds src.val buf0 lit' buf'.val lits ∧ lit'.in_buf = true ∧ lit'.len = lit.len ⦄ := by
  unfold lexer.Literal.spill
  split
  · next hb => exact (WP.spec_ok _).2 ⟨h, hb, rfl⟩
  · next hb =>
    have hb : lit.in_buf = false := by simpa using hb
    obtain ⟨h1, h2, h3⟩ := h.source hb
    have hlen := h.len
    have hs := src.property
    step as ⟨i, hi⟩
    obtain ⟨r, hr, hg, hd⟩ := get_range_eq src lit.start i (by omega) (by omega)
    have hr' : r.val = lits := by rw [hr, h3, hi]
    rw [massert_ok (by scalar_tac)]
    rw [bind_ok, hg, bind_ok, hd, bind_ok]
    obtain ⟨buf1, hb0, hb1⟩ := ok_of_spec (extend_spec buf r (by rw [hr', h1]; exact hroom))
    rw [hb0, bind_ok, WP.spec_ok]
    refine ⟨⟨hlen, h.max, fun h => by simp at h, fun _ => ⟨?_, ?_⟩⟩, rfl, rfl⟩
    · rw [hb1, hr', h1]
    · show buf.val.length = _; rw [h1]

theorem MAX_LITERAL_LEN_spec : MAX_LITERAL_LEN ⦃ n => n.val = maxLiteral ⦄ := by
  unfold MAX_LITERAL_LEN
  have h : (1#usize <<< 29#i32 : Result Usize) ⦃ n => n.val = 2 ^ 29 ⦄ := by
    refine WP.spec_mono (Usize.ShiftLeft_IScalar_spec 1#usize 29#i32 (by decide) ?_) ?_
    · have := System.Platform.numBits_eq; scalar_tac
    · rintro n ⟨h, -⟩
      have hm := usize_max
      rw [h, show (29#i32).toNat = 29 from rfl, Nat.shiftLeft_eq, Nat.mod_eq_of_lt]
      · rfl
      · show 1 * 2 ^ 29 < Usize.size
        scalar_tac
  obtain ⟨i, h1, hi⟩ := ok_of_spec h
  rw [h1, bind_ok]
  step as ⟨j, hj⟩
  rw [hj, hi]; rfl

/-- `Literal::grow` -/
theorem Literal.grow_eq (lit : lexer.Literal) (n : Usize) (h : lit.len.val ≤ maxLiteral) :
    lexer.Literal.grow lit n =
      ok (if lit.len.val + n.val ≤ maxLiteral then .Ok () else .Err Diag.literalTooLong) := by
  obtain ⟨m, hm, hm'⟩ := ok_of_spec MAX_LITERAL_LEN_spec
  unfold lexer.Literal.grow
  rw [hm, bind_ok]
  obtain ⟨d, hd, hd'⟩ := ok_of_spec (Usize.sub_spec (x := m) (y := lit.len) (by rw [hm']; exact h))
  rw [hd, bind_ok]
  split
  · next hgt => rw [ite_eq_right (by scalar_tac), diag.literal_too_long, bind_ok]
  · next hgt => rw [ite_eq_left (by scalar_tac)]

/-- What adding `text` to a literal does: scan.l's `addlit`. A literal that would
grow too long stays as it was. -/
def Added (src buf0 lits text : List U8) (r : core.result.Result Unit diag.PgError)
    (lit' : lexer.Literal) (buf' : List U8) : Prop :=
  if lits.length + text.length ≤ maxLiteral then
    r = .Ok () ∧ Holds src buf0 lit' buf' (lits ++ text)
  else r = .Err Diag.literalTooLong ∧ Holds src buf0 lit' buf' lits

/-- `Literal::add_byte` -/
theorem Literal.add_byte_spec {src : Slice U8} {buf0 : List U8} {lit : lexer.Literal}
    {buf : alloc.vec.Vec U8} {lits : List U8} (b : U8)
    (h : Holds src.val buf0 lit buf.val lits)
    (hroom : buf0.length + lits.length + 1 < 2 ^ 32) :
    lexer.Literal.add_byte lit src b buf ⦃ (r, lit', buf') =>
      Added src.val buf0 lits [b] r lit' buf'.val ⦄ := by
  have hl := h.len
  have hx := h.max
  have h1 : (1#usize).val = 1 := rfl
  unfold lexer.Literal.add_byte
  rw [Literal.grow_eq _ _ (by omega), bind_ok, ← hl, h1]
  by_cases hle : lits.length + 1 ≤ maxLiteral
  · rw [ite_eq_left hle, branch_Ok, bind_ok]
    step with Literal.spill_spec h (by omega) as ⟨lit1, buf1, h2, h3, h4⟩
    obtain ⟨h5, h6⟩ := h2.buffer h3
    have hm := usize_max
    step with alloc.vec.Vec.push_spec as ⟨buf2, h7⟩
    step as ⟨n, hn⟩
    unfold Added
    rw [ite_eq_left (by simpa using hle)]
    refine ⟨rfl, ?_, by simpa using hle, fun h => by simp [h3] at h, fun _ => ⟨?_, h6⟩⟩
    · rw [List.length_append, hl, ← h4, hn]; rfl
    · rw [h7, h5, List.append_assoc]
  · rw [ite_eq_right hle, branch_Err, bind_ok]
    simp only [from_residual_Err, bind_ok, WP.spec_ok]
    unfold Added
    exact (ite_eq_right (by simpa using hle)).mpr ⟨rfl, h⟩

/-- Copying a piece of the source to the end of the buffer. -/
theorem copy_spec {src : Slice U8} {buf0 : List U8} {lit : lexer.Literal}
    {buf : alloc.vec.Vec U8} {lits : List U8} (from_ to_ n : Usize)
    (h : Holds src.val buf0 lit buf.val lits) (hb : lit.in_buf = true)
    (h1 : from_.val ≤ to_.val) (h2 : to_.val ≤ src.val.length) (hn : n.val = to_.val - from_.val)
    (hroom : buf0.length + lits.length + n.val < 2 ^ 32)
    (hle : lits.length + n.val ≤ maxLiteral) :
    (do
      let o ←
        core.slice.Slice.get (core.slice.index.SliceIndexRangeUsizeSlice U8) src
          { start := from_, «end» := to_ }
      let s ←
        core.option.Option.unwrap_or_default (Shared0Slice.Insts.CoreDefaultDefault U8) o
      let buf1 ← alloc.vec.Vec.extend_from_slice core.clone.CloneU8 buf s
      let i2 ← lit.len + n
      ok (core.result.Result.Ok (), { lit with len := i2 }, buf1) :
        Result (core.result.Result Unit diag.PgError × _ × _)) ⦃ (r, lit', buf') =>
      r = .Ok () ∧
        Holds src.val buf0 lit' buf'.val (lits ++ slice src.val from_.val to_.val) ⦄ := by
  obtain ⟨h5, h6⟩ := h.buffer hb
  have hl := h.len
  obtain ⟨r, hr, hg, hd⟩ := get_range_eq src from_ to_ h1 h2
  have hrl : r.val.length = n.val := by rw [hr, slice_length h2, hn]
  rw [hg, bind_ok, hd, bind_ok]
  obtain ⟨buf1, hb0, hb1⟩ := ok_of_spec (extend_spec buf r (by
    rw [hrl, h5, List.length_append]; omega))
  rw [hb0, bind_ok]
  step as ⟨m, hm⟩
  have hsl : (slice src.val from_.val to_.val).length = n.val := by rw [← hr, hrl]
  refine ⟨?_, ?_, fun h => by simp [hb] at h, fun _ => ⟨?_, h6⟩⟩
  · rw [List.length_append, hl, hsl, hm]
  · rw [List.length_append, hsl]; exact hle
  · rw [hb1, h5, hr, List.append_assoc]

/-- `Literal::add_src` -/
theorem Literal.add_src_spec {src : Slice U8} {buf0 : List U8} {lit : lexer.Literal}
    {buf : alloc.vec.Vec U8} {lits : List U8} (from_ to_ : Usize)
    (h : Holds src.val buf0 lit buf.val lits)
    (h1 : from_.val ≤ to_.val) (h2 : to_.val ≤ src.val.length)
    (hroom : buf0.length + lits.length + (to_.val - from_.val) < 2 ^ 32) :
    lexer.Literal.add_src lit src from_ to_ buf ⦃ (r, lit', buf') =>
      Added src.val buf0 lits (slice src.val from_.val to_.val) r lit' buf'.val ⦄ := by
  have hl := h.len
  have hx := h.max
  have hsl : (slice src.val from_.val to_.val).length = to_.val - from_.val := slice_length h2
  unfold lexer.Literal.add_src
  step as ⟨n, hn, hn'⟩
  rw [Literal.grow_eq _ _ (by omega), bind_ok, ← hl]
  by_cases hle : lits.length + n.val ≤ maxLiteral
  · rw [ite_eq_left hle, branch_Ok, bind_ok]
    have hadd : ∀ {r : core.result.Result Unit diag.PgError} {lit' : lexer.Literal} {buf'},
        r = .Ok () → Holds src.val buf0 lit' buf' (lits ++ slice src.val from_.val to_.val) →
        Added src.val buf0 lits (slice src.val from_.val to_.val) r lit' buf' := by
      intro r lit' buf' h3 h4
      unfold Added
      rw [ite_eq_left (by rw [hsl, ← hn]; exact hle)]
      exact ⟨h3, h4⟩
    have hle1 : (from_ ≤ to_) := by scalar_tac
    have hle2 : (to_ ≤ Slice.len src) := by scalar_tac
    dsimp only
    rw [massert_ok (by simp [hle1]), bind_ok, massert_ok (by simp [hle2]), bind_ok]
    split
    · next hb =>
      exact WP.spec_mono (copy_spec from_ to_ n h hb h1 h2 hn (by omega) hle)
        fun ⟨r, lit', buf'⟩ ⟨h3, h4⟩ => hadd h3 h4
    · next hb =>
      have hb : lit.in_buf = false := by simpa using hb
      obtain ⟨h3, h4, h5⟩ := h.source hb
      /- The literal's place, which an empty one moves to `from_`. -/
      obtain ⟨p, hp, hp1⟩ : ∃ p : Usize,
          (if lit.len = 0#usize then ok from_ else ok lit.start : Result Usize) = ok p ∧
            Holds src.val buf0 { lit with start := p } buf.val lits := by
        by_cases h0 : lit.len = 0#usize
        · refine ⟨from_, by rw [ite_eq_left h0], hl, hx, fun _ => ⟨h3, ?_, ?_⟩, fun h => ?_⟩
          · simp only [h0]; show from_.val + 0 ≤ _; omega
          · have h9 : lits = [] := List.eq_nil_of_length_eq_zero (by rw [hl, h0]; rfl)
            simp only [h0]
            rw [h9]
            show [] = slice src.val from_.val (from_.val + 0)
            simp [slice]
          · simp [hb] at h
        · exact ⟨lit.start, by rw [ite_eq_right h0], h⟩
      rw [hp, bind_ok]
      obtain ⟨-, h6, h7⟩ := hp1.source hb
      simp only at h6 h7
      step as ⟨e, he⟩
      split
      · next h8 =>
        have h9 : p.val + lit.len.val = from_.val := by rw [← h8, he]
        step as ⟨m, hm⟩
        refine hadd rfl ⟨?_, ?_, fun _ => ⟨h3, ?_, ?_⟩, fun h => by simp [hb] at h⟩
        · rw [List.length_append, hl, hsl, hm]; omega
        · rw [List.length_append, hsl, ← hn]; exact hle
        · simp only; omega
        · simp only
          rw [h7, h9, slice_append (by omega) h1, hm]
          congr 1; omega
      · step with Literal.spill_spec hp1 (by omega) as ⟨lit1, buf1, h8, h9, h10⟩
        rw [massert_ok hle1, bind_ok, massert_ok hle2, bind_ok]
        exact WP.spec_mono (copy_spec from_ to_ n h8 h9 h1 h2 hn (by omega) hle)
          fun ⟨r, lit', buf'⟩ ⟨h3, h4⟩ => hadd h3 h4
  · rw [ite_eq_right hle, branch_Err, bind_ok]
    simp only [from_residual_Err, bind_ok, WP.spec_ok]
    unfold Added
    exact (ite_eq_right (by rw [hsl, ← hn]; exact hle)).mpr ⟨rfl, h⟩

/-- `Literal::add_utf8` -/
theorem Literal.add_utf8_spec {src : Slice U8} {buf0 : List U8} {lit : lexer.Literal}
    {buf : alloc.vec.Vec U8} {lits : List U8} (c : U32) (hc : c.val ≤ 0x10FFFF)
    (h : Holds src.val buf0 lit buf.val lits)
    (hroom : buf0.length + lits.length + 4 < 2 ^ 32) :
    lexer.Literal.add_utf8 lit src c buf ⦃ (r, lit', buf') =>
      Added src.val buf0 lits (unicode_to_utf8 c.val) r lit' buf'.val ⦄ := by
  have hl := h.len
  have hx := h.max
  have hu : (unicode_to_utf8 c.val).length ≤ 4 := by
    unfold unicode_to_utf8; repeat' split
    all_goals simp
  unfold lexer.Literal.add_utf8
  /- The length that the port computes first. -/
  refine WP.spec_bind (Pₘ := fun n => n.val = (unicode_to_utf8 c.val).length) ?_ ?_
  · unfold unicode_to_utf8
    repeat' split
    all_goals first
      | exact (WP.spec_ok _).2 rfl
      | (exfalso; scalar_tac)
  intro n hn
  rw [Literal.grow_eq _ _ (by omega), bind_ok, ← hl, hn]
  by_cases hle : lits.length + (unicode_to_utf8 c.val).length ≤ maxLiteral
  · rw [ite_eq_left hle, branch_Ok, bind_ok]
    step with Literal.spill_spec h (by omega) as ⟨lit1, buf1, h2, h3, h4⟩
    obtain ⟨h5, h6⟩ := h2.buffer h3
    step with push_utf8_spec c buf1 hc (by rw [h5, List.length_append]; omega) as ⟨buf2, h7⟩
    step as ⟨m, hm⟩
    unfold Added
    rw [ite_eq_left hle]
    refine ⟨rfl, ?_, by simpa using hle, fun h => by simp [h3] at h, fun _ => ⟨?_, h6⟩⟩
    · rw [List.length_append, hl, ← h4, hm, hn]
    · rw [h7, h5, List.append_assoc]
  · rw [ite_eq_right hle, branch_Err, bind_ok]
    simp only [from_residual_Err, bind_ok, WP.spec_ok]
    unfold Added
    exact (ite_eq_right hle).mpr ⟨rfl, h⟩

/-! ### Reading it back -/

/-- The place that `lit` names holds `lits`. -/
structure Spans (src buf : List U8) (lit : lexer.Literal) (lits : List U8) : Prop where
  source : lit.in_buf = false → lit.start.val + lit.len.val ≤ src.length ∧
    lits = slice src lit.start.val (lit.start.val + lit.len.val)
  buffer : lit.in_buf = true → lit.start.val + lit.len.val ≤ buf.length ∧
    lits = slice buf lit.start.val (lit.start.val + lit.len.val)

theorem Holds.spans {src buf0 buf lits : List U8} {lit : lexer.Literal}
    (h : Holds src buf0 lit buf lits) : Spans src buf lit lits := by
  refine ⟨fun hb => (h.source hb).2, fun hb => ?_⟩
  obtain ⟨h1, h2⟩ := h.buffer hb
  have h3 := h.len
  rw [h1, List.length_append, h2]
  refine ⟨by omega, ?_⟩
  simp [slice, ← h3]

theorem Holds.buf_length {src buf0 buf lits : List U8} {lit : lexer.Literal}
    (h : Holds src buf0 lit buf lits) : buf.length ≤ buf0.length + lits.length := by
  cases hb : lit.in_buf
  · rw [(h.source hb).1]; omega
  · rw [(h.buffer hb).1, List.length_append]

theorem Spans.length {src buf lits : List U8} {lit : lexer.Literal} (h : Spans src buf lit lits) :
    lits.length = lit.len.val := by
  cases hb : lit.in_buf
  · obtain ⟨h1, h2⟩ := h.source hb
    rw [h2, slice_length h1]; omega
  · obtain ⟨h1, h2⟩ := h.buffer hb
    rw [h2, slice_length h1]; omega

/-- `Literal::len` -/
theorem Literal.len_eq (lit : lexer.Literal) : lexer.Literal.impl.len lit = ok lit.len := rfl

/-- `Literal::bytes` -/
theorem Literal.bytes_spec {src buf : Slice U8} {lit : lexer.Literal} {lits : List U8}
    (h : Spans src.val buf.val lit lits) :
    lexer.Literal.bytes lit src buf ⦃ r => r.val = lits ⦄ := by
  unfold lexer.Literal.bytes
  obtain ⟨base, hbase, h1, h2⟩ : ∃ base : Slice U8,
      (if lit.in_buf then ok buf else ok src : Result (Slice U8)) = ok base ∧
        lit.start.val + lit.len.val ≤ base.val.length ∧
        lits = slice base.val lit.start.val (lit.start.val + lit.len.val) := by
    cases hb : lit.in_buf
    · exact ⟨src, rfl, h.source hb⟩
    · exact ⟨buf, rfl, h.buffer hb⟩
  have hs := base.property
  rw [hbase, bind_ok]
  step as ⟨i, hi⟩
  rw [massert_ok (by scalar_tac), bind_ok]
  obtain ⟨r, hr, hg, hd⟩ := get_range_eq base lit.start i (by omega) (by omega)
  rw [hg, bind_ok, hd, WP.spec_ok, hr, h2, hi]

/-- `Literal::truncate` -/
theorem Literal.truncate_spec {src buf lits : List U8} {lit : lexer.Literal} (n : Usize)
    (h : Spans src buf lit lits) :
    lexer.Literal.truncate lit n ⦃ lit' => Spans src buf lit' (lits.take n.val) ⦄ := by
  unfold lexer.Literal.truncate
  have hm : (core.cmp.impls.OrdUsize.min lit.len n).val = min lit.len.val n.val := by
    unfold core.cmp.impls.OrdUsize.min
    split <;> scalar_tac
  rw [lift_eq, bind_ok, WP.spec_ok]
  refine ⟨fun hb => ?_, fun hb => ?_⟩
  · obtain ⟨h1, h2⟩ := h.source hb
    simp only [hm]
    refine ⟨by omega, ?_⟩
    rw [h2]
    simp only [slice, List.take_take]
    congr 1; omega
  · obtain ⟨h1, h2⟩ := h.buffer hb
    simp only [hm]
    refine ⟨by omega, ?_⟩
    rw [h2]
    simp only [slice, List.take_take]
    congr 1; omega

/-- `Literal::span` -/
theorem Literal.span_spec {src buf lits : List U8} {lit : lexer.Literal}
    (h : Spans src buf lit lits) (hs : src.length < 2 ^ 32) (hb : buf.length < 2 ^ 32) :
    lexer.Literal.span lit ⦃ sp =>
      valOf src buf (.Str sp) = .str lits ∧ spanOk src buf (.Str sp) ⦄ := by
  have h1 : lit.start.val + lit.len.val < 2 ^ 32 := by
    cases hb' : lit.in_buf
    · have := (h.source hb').1; omega
    · have := (h.buffer hb').1; omega
  unfold lexer.Literal.span
  simp only [lift_eq, bind_ok]
  split
  · next hb' =>
    obtain ⟨h2, h3⟩ := h.buffer hb'
    rw [WP.spec_ok]
    simp only [valOf, spanOk]
    rw [cast_u32 (by omega), cast_u32 (by omega), h3]
    exact ⟨by simp [slice], h2⟩
  · next hb' =>
    obtain ⟨h2, h3⟩ := h.source (by simpa using hb')
    rw [WP.spec_ok]
    simp only [valOf, spanOk]
    rw [cast_u32 (by omega), cast_u32 (by omega), h3]
    exact ⟨by simp [slice], h2⟩

end ScanL
