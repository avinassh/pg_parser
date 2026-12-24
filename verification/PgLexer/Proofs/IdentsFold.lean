/-
The scansup.c helpers of `idents.rs`: folding an identifier to lower case, and
cutting a long one.
-/
import PgLexer.Proofs.Literal
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL

namespace Idents

/-! ### Folding -/

/-- One byte of `downcase`. -/
def lower (b : U8) : U8 :=
  if 65 ≤ b.val ∧ b.val ≤ 90 then ⟨BitVec.ofNat 8 (b.val + 32)⟩ else b

theorem downcase_eq (l : List U8) : downcase l = l.map lower := rfl

theorem downcase_length (l : List U8) : (downcase l).length = l.length := by
  rw [downcase_eq, List.length_map]

/-- `A` to `Z`. -/
def upper (b : U8) : Bool := decide (65 ≤ b.val ∧ b.val ≤ 90)

theorem is_ascii_uppercase_eq (b : U8) :
    pg_lexer.core.num.U8.is_ascii_uppercase b = ok (upper b) := by
  unfold pg_lexer.core.num.U8.is_ascii_uppercase upper
  exact Enc.between b 65#u8 90#u8

theorem make_ascii_lowercase_eq (b : U8) :
    pg_lexer.core.num.U8.make_ascii_lowercase b = ok (lower b) := by
  have hm : (pg_lexer.core.num.ASCII_CASE_MASK).val = 32 := by
    unfold pg_lexer.core.num.ASCII_CASE_MASK; rfl
  have h1 : (UScalar.cast_fromBool .U8 true).val = 1 := rfl
  have h0 : (UScalar.cast_fromBool .U8 false).val = 0 := rfl
  unfold pg_lexer.core.num.U8.make_ascii_lowercase pg_lexer.core.num.U8.to_ascii_lowercase
  rw [is_ascii_uppercase_eq, bind_ok, lift_eq, bind_ok]
  cases h : upper b
  · obtain ⟨i, hi, hv⟩ := ok_of_spec (U8.mul_spec (x := UScalar.cast_fromBool .U8 false)
      (y := pg_lexer.core.num.ASCII_CASE_MASK) (by rw [h0]; simp))
    have hv : i = 0#u8 := UScalar.eq_of_val_eq (by rw [hv, h0]; simp)
    rw [hi, bind_ok, hv]
    apply congrArg; revert h; revert b; each_byte
  · obtain ⟨i, hi, hv⟩ := ok_of_spec (U8.mul_spec (x := UScalar.cast_fromBool .U8 true)
      (y := pg_lexer.core.num.ASCII_CASE_MASK) (by rw [h1, hm]; scalar_tac))
    have hv : i = 32#u8 := UScalar.eq_of_val_eq (by rw [hv, h1, hm]; rfl)
    rw [hi, bind_ok, hv]
    apply congrArg; revert h; revert b; each_byte

/-- `<[u8]>::make_ascii_lowercase`, from `i` on. -/
theorem lowercase_loop_spec (s : Slice U8) (i : Usize) (h : i.val ≤ s.val.length) :
    pg_lexer.core.slice.ascii.SliceU8.make_ascii_lowercase_loop s i
      ⦃ r => r.val = s.val.take i.val ++ (s.val.drop i.val).map lower ⦄ := by
  induction hn : s.val.length - i.val generalizing s i with
  | zero =>
    unfold pg_lexer.core.slice.ascii.SliceU8.make_ascii_lowercase_loop
    dsimp only
    rw [ite_eq_right (by scalar_tac), WP.spec_ok, List.take_of_length_le (by omega),
      List.drop_eq_nil_of_le (by omega)]
    simp
  | succ n ih =>
    have h1 : i.val < s.val.length := by omega
    unfold pg_lexer.core.slice.ascii.SliceU8.make_ascii_lowercase_loop
    dsimp only
    rw [ite_eq_left (by scalar_tac)]
    step as ⟨b, back, hb, hback⟩
    rw [make_ascii_lowercase_eq, bind_ok]
    step as ⟨i2, hi2⟩
    have hs : (back (lower b)).val = s.val.set i.val (lower b) := by rw [hback]; simp
    have hl : (back (lower b)).val.length = s.val.length := by rw [hs, List.length_set]
    refine WP.spec_mono (ih (back (lower b)) i2 (by omega) (by omega)) ?_
    intro r hr
    rw [hr, hs, hi2, List.drop_eq_getElem_cons h1, List.map_cons, ← hb,
      List.drop_set_of_lt (by omega), List.take_succ_eq_append_getElem (by simpa using h1)]
    simp [List.take_set_of_le]

/-- `<[u8]>::make_ascii_lowercase` -/
theorem lowercase_spec (s : Slice U8) :
    pg_lexer.core.slice.ascii.SliceU8.make_ascii_lowercase s ⦃ r => r.val = downcase s.val ⦄ := by
  refine WP.spec_mono (lowercase_loop_spec s 0#usize (Nat.zero_le _)) ?_
  intro r hr
  rw [hr]; rfl

/-- `has_upper` -/
theorem has_upper_loop_spec (i : Usize) (s : Slice U8) :
    idents.has_upper_loop i s ⦃ r => r = (s.val.drop i.val).any upper ⦄ := by
  unfold idents.has_upper_loop
  rw [get_eq, bind_ok]
  by_cases hlt : i.val < s.val.length
  · rw [getElem?_eq_byteAt hlt]
    simp only [is_ascii_uppercase_eq, bind_ok]
    rw [drop_eq_cons hlt, List.any_cons]
    split
    · next h => rw [WP.spec_ok, h]; rfl
    · next h =>
      step as ⟨i1, hi1⟩
      refine WP.spec_mono (has_upper_loop_spec i1 s) ?_
      intro r hr
      rw [hr, hi1]
      simp [h]
  · rw [List.getElem?_eq_none (by omega), List.drop_eq_nil_of_le (by omega)]
    exact (WP.spec_ok _).2 rfl
termination_by s.val.length - i.val
decreasing_by scalar_decr_tac

/-- Without an upper-case letter, folding changes nothing. -/
theorem downcase_of_not_upper {l : List U8} (h : l.any upper = false) : downcase l = l := by
  rw [downcase_eq]
  conv_rhs => rw [← List.map_id l]
  apply List.map_congr_left
  intro b hb
  have := List.any_eq_false.1 h b hb
  simp only [upper, decide_eq_true_eq] at this
  unfold lower
  rw [ite_eq_right this]
  rfl

/-! ### Cutting -/

theorem NAMEDATALEN_val : NAMEDATALEN.val = namedatalen := by unfold NAMEDATALEN; rfl

/-- What cutting `ident` gives: the length that stays, and a notice if that is
not all of it. -/
def Cut (ident : List U8) (notices : List diag.Notice)
    (r : core.result.Result Usize diag.PgError) (notices' : List diag.Notice) : Prop :=
  if ident.length < namedatalen then
    ∃ n : Usize, r = .Ok n ∧ n.val = ident.length ∧ notices' = notices
  else match Diag.truncationNotice ident (mbcliplen ident (namedatalen - 1)) with
    | .Ok notice => ∃ n : Usize, r = .Ok n ∧ n.val = mbcliplen ident (namedatalen - 1) ∧
        notices' = notices ++ [notice]
    | .Err e => r = .Err e ∧ notices' = notices

theorem Cut.le {ident : List U8} {notices notices' : List diag.Notice} {n : Usize}
    (h : Cut ident notices (.Ok n) notices') : n.val ≤ ident.length := by
  unfold Cut at h
  split at h
  · obtain ⟨m, h1, h2, -⟩ := h
    cases h1; omega
  · split at h
    · obtain ⟨m, h1, h2, -⟩ := h
      have := Enc.mbcliplen_le ident (namedatalen - 1)
      cases h1; omega
    · obtain ⟨h1, -⟩ := h
      cases h1

theorem Cut.short {ident : List U8} {notices : List diag.Notice} {n : Usize}
    (h : ident.length < namedatalen) (hn : n.val = ident.length) :
    Cut ident notices (.Ok n) notices := by
  unfold Cut; rw [ite_eq_left h]; exact ⟨n, rfl, hn, rfl⟩

theorem Cut.notice {ident : List U8} {notices : List diag.Notice} {n : Usize} {x : diag.Notice}
    (h : ¬ ident.length < namedatalen)
    (hx : Diag.truncationNotice ident (mbcliplen ident (namedatalen - 1)) = .Ok x)
    (hn : n.val = mbcliplen ident (namedatalen - 1)) :
    Cut ident notices (.Ok n) (notices ++ [x]) := by
  unfold Cut; rw [ite_eq_right h, hx]; exact ⟨n, rfl, hn, rfl⟩

theorem Cut.err {ident : List U8} {notices : List diag.Notice} {e : diag.PgError}
    (h : ¬ ident.length < namedatalen)
    (hx : Diag.truncationNotice ident (mbcliplen ident (namedatalen - 1)) = .Err e) :
    Cut ident notices (.Err e) notices := by
  unfold Cut; rw [ite_eq_right h, hx]; exact ⟨rfl, rfl⟩

/-- `truncate_identifier` -/
theorem truncate_identifier_spec (s : Slice U8) (notices : alloc.vec.Vec diag.Notice)
    (h : s.val.length < 2 ^ 32) (hn : notices.val.length + 1 < 2 ^ 32) :
    idents.truncate_identifier s true notices
      ⦃ (r, notices') => Cut s.val notices.val r notices'.val ⦄ := by
  have hd := NAMEDATALEN_val
  have hnd : namedatalen = 64 := rfl
  have hm := usize_max
  have hls : (Slice.len s).val = s.val.length := by simp
  unfold idents.truncate_identifier
  dsimp only
  split
  · next h1 => exact (WP.spec_ok _).2 (Cut.short (by scalar_tac) hls)
  · next h1 =>
    have h1 : ¬ s.val.length < namedatalen := by scalar_tac
    step as ⟨i1, hi1⟩
    have hi1 : i1.val = namedatalen - 1 := by rw [hi1, hd]
    obtain ⟨len, hlen, hlv⟩ := ok_of_spec (mbcliplen_spec s i1 h (by omega))
    have hle := Enc.mbcliplen_le s.val (namedatalen - 1)
    rw [hi1, Nat.min_eq_left (by omega)] at hlv
    rw [hlen, bind_ok]
    simp only [diag.truncation_notice, bind_ok, hlv, ite_true]
    cases ht : Diag.truncationNotice s.val (mbcliplen s.val (namedatalen - 1)) with
    | Ok notice =>
      rw [branch_Ok, bind_ok]
      dsimp only
      obtain ⟨v, hv, hvv⟩ := ok_of_spec (alloc.vec.Vec.push_spec notices notice (by omega))
      rw [hv, bind_ok]
      refine (WP.spec_ok _).2 ?_
      show Cut _ _ _ v.val
      rw [hvv]
      exact Cut.notice h1 ht hlv
    | Err e =>
      rw [branch_Err, bind_ok]
      dsimp only
      rw [from_residual_Err, bind_ok]
      exact (WP.spec_ok _).2 (Cut.err h1 ht)

/-- `buf.get_mut(start..)`: the end of the slice, and how what is written to it
goes back. -/
theorem get_mut_from (s : Slice U8) (start : Usize) (h : start.val ≤ s.val.length) :
    ∃ (t : Slice U8) (back : Option (Slice U8) → Slice U8),
      core.slice.Slice.get_mut (pg_lexer.core.slice.index.SliceIndexRangeFromUsizeSlice U8) s
        { start } = ok (some t, back) ∧ t.val = s.val.drop start.val ∧
      ∀ t' : Slice U8, t'.val.length = t.val.length →
        (back (some t')).val = s.val.take start.val ++ t'.val := by
  have hd : (s.drop start).val = s.val.drop start.val := by simp [Slice.drop]
  simp only [core.slice.Slice.get_mut,
    pg_lexer.core.slice.index.SliceIndexRangeFromUsizeSlice.get_mut]
  rw [ite_eq_left (by scalar_tac)]
  refine ⟨_, _, rfl, hd, fun t' ht => ?_⟩
  rw [hd, List.length_drop] at ht
  simp only [Slice.from_val, List.setSlice!]
  rw [← ht, Nat.min_self, List.take_length, List.drop_eq_nil_of_le (by omega), List.append_nil]

/-- What `downcase_truncate_identifier` leaves in the buffer. -/
structure Folded (text buf0 : List U8) (notices : List diag.Notice)
    (r : core.result.Result (core.ops.range.Range U32) diag.PgError) (buf : List U8)
    (notices' : List diag.Notice) : Prop where
  prefix_ : buf0 <+: buf
  length : buf.length ≤ buf0.length + text.length
  result : match r with
    | .Ok range => ∃ n : Usize, Cut (downcase text) notices (.Ok n) notices' ∧
        range.start.val = buf0.length ∧ range.end.val = buf0.length + n.val ∧
        buf = buf0 ++ (downcase text).take n.val
    | .Err e => Cut (downcase text) notices (.Err e) notices'

/-- `downcase_truncate_identifier` -/
theorem downcase_truncate_spec (s : Slice U8) (buf : alloc.vec.Vec U8)
    (notices : alloc.vec.Vec diag.Notice) (h : buf.val.length + s.val.length < 2 ^ 32)
    (hn : notices.val.length + 1 < 2 ^ 32) :
    idents.downcase_truncate_identifier s true buf notices
      ⦃ (r, buf', notices') => Folded s.val buf.val notices.val r buf'.val notices'.val ⦄ := by
  have hm := usize_max
  have hls : (Slice.len s).val = s.val.length := by simp
  have hlb : (alloc.vec.Vec.len buf).val = buf.val.length := by simp
  unfold idents.downcase_truncate_identifier
  dsimp only
  obtain ⟨buf1, hb1, hb1v⟩ := ok_of_spec (extend_spec buf s h)
  rw [hb1, bind_ok]
  simp only [lift_eq, bind_ok, alloc.vec.Vec.deref_mut, uncurry_apply_pair]
  have hslice : buf1.slice.val = buf.val ++ s.val := hb1v
  obtain ⟨t, back, hg, ht, hback⟩ := get_mut_from buf1.slice (alloc.vec.Vec.len buf)
    (by rw [hslice, List.length_append, hlb]; omega)
  simp only [hg, bind_ok, uncurry_apply_pair]
  rw [hslice, hlb, List.drop_left] at ht
  rw [hslice, hlb, List.take_left] at hback
  obtain ⟨t1, ht1, ht1v⟩ := ok_of_spec (lowercase_spec t)
  rw [ht] at ht1v
  have hlt1 : t1.val.length = s.val.length := by rw [ht1v, downcase_length]
  have hback := hback t1 (by rw [hlt1, ht])
  rw [ht1v] at hback
  simp only [ht1, bind_ok]
  obtain ⟨⟨r, notices1⟩, hr, hrv⟩ := ok_of_spec (truncate_identifier_spec t1 notices (by omega) hn)
  simp only [hr, bind_ok, uncurry_apply_pair]
  have hrv : Cut (downcase s.val) notices.val r notices1.val := by rw [← ht1v]; exact hrv
  cases r with
  | Ok n =>
    have hle := hrv.le
    rw [downcase_length] at hle
    rw [branch_Ok, bind_ok]
    dsimp only
    step as ⟨e, he⟩
    obtain ⟨buf3, hb3, hb3v⟩ : ∃ v : alloc.vec.Vec U8,
        alloc.vec.Vec.truncate alloc.alloc.Global
          ({ slice := back (some t1) } : alloc.vec.Vec U8) e = ok v ∧
          v.val = buf.val ++ (downcase s.val).take n.val := by
      refine ⟨_, rfl, ?_⟩
      rw [alloc.vec.Vec.from_val]
      show (back (some t1)).val.take e.val = _
      rw [hback, he, hlb, List.take_length_add_append]
    rw [hb3, bind_ok]
    refine (WP.spec_ok _).2 ⟨?_, ?_, n, hrv, ?_, ?_, hb3v⟩
    · show buf.val <+: buf3.val
      rw [hb3v]; exact List.prefix_append _ _
    · show buf3.val.length ≤ _
      rw [hb3v, List.length_append, List.length_take, downcase_length]; omega
    · show (UScalar.cast .U32 (alloc.vec.Vec.len buf)).val = _
      rw [cast_u32 (by omega), hlb]
    · show (UScalar.cast .U32 e).val = _
      rw [cast_u32 (by omega), he, hlb]
  | Err e =>
    rw [branch_Err, bind_ok]
    dsimp only
    rw [from_residual_Err, bind_ok]
    refine (WP.spec_ok _).2 ⟨?_, ?_, hrv⟩
    · show buf.val <+: (back (some t1)).val
      rw [hback]; exact List.prefix_append _ _
    · show (back (some t1)).val.length ≤ _
      rw [hback, List.length_append, downcase_length]

/-! ### The value of an identifier -/

/-- How the call ends that returns `IDENT` with the text `res`, or fails. -/
def identOutcome (st : St) (res : core.result.Result (List U8) diag.PgError)
    (notices : List diag.Notice) : Outcome :=
  ⟨match res with
    | .Ok x => .Ok ⟨258#u16, .str x, st.yylloc, st.pos⟩
    | .Err e => .Err e, notices⟩

/-- The text that is left of `ident`. -/
def cutText (ident : List U8) (r : core.result.Result Usize diag.PgError) :
    core.result.Result (List U8) diag.PgError :=
  match r with
  | .Ok n => .Ok (ident.take n.val)
  | .Err e => .Err e

/-- The machine's answer, from what the port's `truncate_identifier` leaves. -/
theorem Cut.answer {ident : List U8} {notices0 notices' : List diag.Notice}
    {r : core.result.Result Usize diag.PgError} (h : Cut ident notices0 r notices') :
    ∃ notices, notices' = notices0 ++ notices ∧ notices.length ≤ 1 ∧
      ∀ c st, st.notices = [] → after c (truncate_identifier_and_return st ident) =
        some (identOutcome st (cutText ident r) notices) := by
  unfold Cut at h
  split at h
  · next h1 =>
    obtain ⟨n, rfl, hn, rfl⟩ := h
    refine ⟨[], by simp, by simp, fun c st hs => ?_⟩
    unfold truncate_identifier_and_return
    simp only [identOutcome, cutText, hn, List.take_length]
    rw [ite_eq_left h1, St.ret, after, hs]
  · next h1 =>
    split at h
    · next x hx =>
      obtain ⟨n, rfl, hn, rfl⟩ := h
      refine ⟨[x], rfl, by simp, fun c st hs => ?_⟩
      unfold truncate_identifier_and_return
      rw [ite_eq_right h1]
      simp only [hx, identOutcome, cutText, hn]
      rw [St.ret, after, hs, List.nil_append]
    · next e hx =>
      obtain ⟨rfl, rfl⟩ := h
      refine ⟨[], by simp, by simp, fun c st hs => ?_⟩
      unfold truncate_identifier_and_return
      rw [ite_eq_right h1]
      simp only [hx, identOutcome, cutText]
      rw [St.raise, after, hs]

/-- `r`, and what `sink'` has more than `sink`, is what
`truncate_identifier_and_return` makes of `ident`. -/
def Value (src ident : List U8) (sink : token.Sink)
    (r : core.result.Result token.StrSpan diag.PgError) (sink' : token.Sink) : Prop :=
  ∃ (res : core.result.Result (List U8) diag.PgError) (notices : List diag.Notice),
    (∀ c st, st.notices = [] → after c (truncate_identifier_and_return st ident) =
      some (identOutcome st res notices)) ∧
    sink'.notices.val = sink.notices.val ++ notices ∧ notices.length ≤ 1 ∧
    sink.buf.val <+: sink'.buf.val ∧
    sink'.buf.val.length ≤ sink.buf.val.length + ident.length ∧
    match r, res with
    | .Ok sp, .Ok x => valOf src sink'.buf.val (.Str sp) = .str x ∧
        spanOk src sink'.buf.val (.Str sp)
    | .Err e, .Err e' => e' = e
    | _, _ => False

/-- `folded_identifier_value` -/
theorem folded_identifier_value_spec (src : List U8) (s : Slice U8) (sink : token.Sink)
    (h : sink.buf.val.length + s.val.length < 2 ^ 32) (hn : sink.notices.val.length + 1 < 2 ^ 32) :
    idents.folded_identifier_value s sink
      ⦃ (r, sink', back) => Value src (downcase s.val) sink r sink' ∧ back = id ⦄ := by
  unfold idents.folded_identifier_value
  obtain ⟨⟨r, v, v1⟩, hr, hrv⟩ := ok_of_spec (downcase_truncate_spec s sink.buf sink.notices h hn)
  have hrv : Folded s.val sink.buf.val sink.notices.val r v.val v1.val := hrv
  simp only [hr, bind_ok, uncurry_apply_pair]
  obtain ⟨h1, h2, h3⟩ := hrv
  cases r with
  | Ok range =>
    simp only at h3
    obtain ⟨n, hc, h4, h5, h6⟩ := h3
    obtain ⟨notices, h7, h8, h9⟩ := hc.answer
    rw [branch_Ok, bind_ok]
    dsimp only
    step as ⟨i, hi⟩
    have hle := hc.le
    refine ⟨⟨.Ok ((downcase s.val).take n.val), notices, h9, h7, h8, h1,
      by rw [downcase_length]; exact h2, ?_⟩, rfl⟩
    have hi : i.val = n.val := by omega
    simp only [valOf, spanOk, h4, hi, h6, List.length_append, List.length_take]
    refine ⟨?_, by omega⟩
    rw [List.drop_left, List.take_take, Nat.min_self]
  | Err e =>
    obtain ⟨notices, h7, h8, h9⟩ := Cut.answer h3
    rw [branch_Err, bind_ok]
    dsimp only
    rw [from_residual_Err, bind_ok]
    exact (WP.spec_ok _).2 ⟨⟨.Err e, notices, h9, h7, h8, h1,
      by rw [downcase_length]; exact h2, rfl⟩, rfl⟩

/-- `Lexer::identifier_value` -/
theorem identifier_value_spec (self : lexer.Lexer) (start e : Usize) (sink : token.Sink)
    (hlen : (strBytes self.src).val.length ≤ 2 ^ 30) (h1 : start.val ≤ e.val)
    (h2 : e.val ≤ (strBytes self.src).val.length)
    (h : sink.buf.val.length + (e.val - start.val) < 2 ^ 32)
    (hn : sink.notices.val.length + 1 < 2 ^ 32) :
    idents.Lexer.identifier_value self start e sink ⦃ (r, sink', back) =>
      Value (strBytes self.src).val (downcase (slice (strBytes self.src).val start.val e.val))
        sink r sink' ∧ back = id ⦄ := by
  unfold idents.Lexer.identifier_value
  obtain ⟨t, ht, hg, hd⟩ := get_range_eq (strBytes self.src) start e h1 h2
  have hl : t.val.length = e.val - start.val := by rw [ht, slice_length h2]
  have hls : (Slice.len t).val = t.val.length := by simp
  have hnd := NAMEDATALEN_val
  rw [bytes_eq, bind_ok, hg, bind_ok, hd, bind_ok, ← ht]
  dsimp only
  have hf := folded_identifier_value_spec (strBytes self.src).val t sink (by omega) hn
  split
  · next h3 =>
    obtain ⟨b, hb, hbv⟩ := ok_of_spec (has_upper_loop_spec 0#usize t)
    unfold idents.has_upper
    rw [hb, bind_ok]
    split
    · exact hf
    · next h4 =>
      have h4 : t.val.any upper = false := by
        rw [hbv] at h4
        simpa using h4
      simp only [lift_eq, bind_ok]
      rw [downcase_of_not_upper h4]
      have h5 : t.val.length < namedatalen := by scalar_tac
      obtain ⟨h6, h7⟩ := valOf_source (buf := sink.buf.val) hlen h1 h2
        (l := Slice.len t) (by rw [hls, hl])
      refine (WP.spec_ok _).2 ⟨⟨.Ok t.val, [], fun c st hs => ?_, by simp, by simp,
        List.prefix_refl _, by omega, ?_, h7⟩, rfl⟩
      · unfold truncate_identifier_and_return identOutcome
        rw [ite_eq_left h5, St.ret, after, hs]
      · rw [h6, ht]; rfl
  · exact hf

theorem IDENT_eq : pg_grammar_tables.pg18.tok.IDENT = 258#u16 := by
  unfold pg_grammar_tables.pg18.tok.IDENT; rfl

theorem UIDENT_eq : pg_grammar_tables.pg18.tok.UIDENT = 259#u16 := by
  unfold pg_grammar_tables.pg18.tok.UIDENT; rfl

/-- What is left to do for an identifier that ends at `e`, once it has its
value: return `IDENT`, or the error. -/
theorem Value.tail {self : lexer.Lexer} {start e : Usize} {ident : List U8}
    {sink sink' : token.Sink} {r : core.result.Result token.StrSpan diag.PgError}
    {back : token.Sink → token.Sink}
    (h : Value (strBytes self.src).val ident sink r sink')
    (hlen : (strBytes self.src).val.length ≤ 2 ^ 30) (h1 : start.val < e.val)
    (h2 : e.val ≤ (strBytes self.src).val.length) (hi : ident.length ≤ e.val - start.val)
    (hrun : ∀ st, Idle st start.val → ∃ st', st'.notices = [] ∧ st'.yylloc = start.val ∧
      st'.pos = e.val ∧
      run (ctx self) st = after (ctx self) (truncate_identifier_and_return st' ident)) :
    (do
      let cf ← core.result.Result.Insts.CoreOpsTry.branch r
      match cf with
      | core.ops.control_flow.ControlFlow.Continue val =>
        let (t, self1) ←
          lexer.Lexer.token self pg_grammar_tables.pg18.tok.IDENT start e
            (token.TokenValue.Str val)
        ok (core.result.Result.Ok t, self1, sink', back)
      | core.ops.control_flow.ControlFlow.Break residual =>
        let r1 ←
          core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual
            token.Token (core.convert.FromSame diag.PgError) residual
        ok (r1, self, sink', back) :
      Result (core.result.Result token.Token diag.PgError × lexer.Lexer × token.Sink ×
        (token.Sink → token.Sink)))
      ⦃ (r, self', sink'', back') =>
        Lexes self start.val sink r self' sink'' ∧ back' = back ⦄ := by
  rw [IDENT_eq]
  obtain ⟨res, notices, ha, h3, h4, h5, h6, h7⟩ := h
  have hans : Answers (ctx self) start.val
      (identOutcome { pos := e.val, yylloc := start.val } res notices) := by
    intro st hs
    obtain ⟨st', g1, g2, g3, g4⟩ := hrun st hs
    rw [g4, ha _ _ g1]
    simp only [identOutcome, g2, g3]
  cases r with
  | Ok sp =>
    cases res with
    | Err e' => exact h7.elim
    | Ok x =>
      rw [branch_Ok, bind_ok]
      dsimp only
      rw [token_eq, bind_ok]
      have c1 := cast_u32 (n := start) (by omega)
      have c2 := cast_u32 (n := e) (by omega)
      refine (WP.spec_ok _).2 ⟨⟨_, hans, ?_⟩, rfl⟩
      exact { src := rfl, cfg := rfl, notices := h3, buf := h5,
              result := ⟨rfl, c1.symm, c2.symm, c2.symm, by rw [c2]; exact h2, h7.1.symm, h7.2,
                by rw [c2]; omega, by rw [c2]; show notices.length + _ ≤ _; omega⟩ }
  | Err e' =>
    cases res with
    | Ok x => exact h7.elim
    | Err e'' =>
      rw [branch_Err, bind_ok]
      dsimp only
      rw [from_residual_Err, bind_ok]
      refine (WP.spec_ok _).2 ⟨⟨_, hans, ?_⟩, rfl⟩
      exact { src := rfl, cfg := rfl, notices := h3, buf := h5, result := h7 }

end Idents

end ScanL
