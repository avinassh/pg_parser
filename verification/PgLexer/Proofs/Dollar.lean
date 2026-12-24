/-
`dollar.rs`: dollar-quoted strings, and a `$` that starts none.

The machine looks at every `$` in a string as a possible delimiter and adds
the text between to the literal a piece at a time; the Rust function searches
for the first place that has the text of the opening delimiter. The two agree
because no delimiter starts inside a tag (`Dollar.turn_body`), and because a
delimiter with the opening one's text has its length too (`Dollar.run_close`).
-/
import PgLexer.Proofs.Params
import PgLexer.Proofs.DollarRun
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL.Dollar

/-- `dollar::dolq_tag_end`'s loop -/
theorem dolq_tag_end_loop_spec (s : Slice U8) (e : Usize) (hs : s.val.length ≤ 2 ^ 30) :
    dollar.dolq_tag_end_loop s e
      ⦃ r => r.val = e.val + span dolq_cont.has (s.val.drop e.val) ⦄ := by
  unfold dollar.dolq_tag_end_loop
  reads [Classes.is_dolq_cont_eq]
  split
  · next hb =>
    have hlt := lt_of_byteAt_ne (l := s.val) (i := e.val)
      (by rintro h; rw [h] at hb; exact absurd hb (by decide))
    step as ⟨e1, he1⟩
    apply WP.spec_mono (dolq_tag_end_loop_spec s e1 hs)
    intro r hr
    rw [hr, he1, span_drop hlt, ite_eq_left hb]; omega
  · next hb =>
    rw [WP.spec_ok, span_drop_eq_zero (fun _ => by simpa using hb)]; rfl
termination_by s.val.length - e.val
decreasing_by scalar_decr_tac

/-- `dollar::dolq_tag_end` -/
theorem dolq_tag_end_spec (s : Slice U8) (i : Usize) (hs : s.val.length ≤ 2 ^ 30) :
    dollar.dolq_tag_end s i ⦃ r => r.val = tagEnd s.val i.val ⦄ := by
  unfold dollar.dolq_tag_end tagEnd
  reads [Classes.is_dolq_start_eq]
  split
  · next hb =>
    have hlt := lt_of_byteAt_ne (l := s.val) (i := i.val)
      (by rintro h; rw [h] at hb; exact absurd hb (by decide))
    step as ⟨e1, he1⟩
    apply WP.spec_mono (dolq_tag_end_loop_spec s e1 hs)
    intro r hr
    rw [hr, he1]
  · exact (WP.spec_ok _).2 rfl

/-- `s.get(a..a + len)` -/
theorem get_len_eq (s : Slice U8) (a e : Usize) (n : Nat) (he : e.val = a.val + n) :
    ∃ o : Option (Slice U8), core.slice.Slice.get (core.slice.index.SliceIndexRangeUsizeSlice U8) s
        { start := a, «end» := e } = ok o ∧
      match o with
      | some r => a.val + n ≤ s.val.length ∧ r.val = (s.val.drop a.val).take n
      | none => s.val.length < a.val + n := by
  simp only [core.slice.Slice.get, core.slice.index.SliceIndexRangeUsizeSlice.get]
  split
  · next h =>
    refine ⟨_, rfl, by scalar_tac, ?_⟩
    simp [List.slice, he]
  · next h => exact ⟨_, rfl, by scalar_tac⟩

/-- `dollar::same_bytes`, of a text inside the source and another. -/
theorem same_bytes_spec (s : Slice U8) (a b len : Usize) (hs : s.val.length ≤ 2 ^ 30)
    (ha : a.val + len.val ≤ s.val.length) (hb : b.val ≤ s.val.length) :
    dollar.same_bytes s a b len
      ⦃ r => r = true ↔ (s.val.drop b.val).take len.val = (s.val.drop a.val).take len.val ⦄ := by
  unfold dollar.same_bytes
  step as ⟨i, hi⟩
  obtain ⟨o, ho, ho'⟩ := get_len_eq s a i len.val hi
  rw [ho, bind_ok]
  step as ⟨i1, hi1⟩
  obtain ⟨o1, ho1, ho1'⟩ := get_len_eq s b i1 len.val hi1
  rw [ho1, bind_ok]
  cases o with
  | none => simp only at ho'; omega
  | some x =>
    simp only at ho' ⊢
    cases o1 with
    | none =>
      simp only at ho1' ⊢
      rw [WP.spec_ok]
      constructor
      · intro h; cases h
      · intro h
        have := congrArg List.length h
        simp only [List.length_take, List.length_drop] at this; omega
    | some y =>
      simp only at ho1' ⊢
      refine WP.spec_mono (core.slice.cmp.PartialEqSlice.eq_homo_spec _ x y (fun x y => ?_)) ?_
      · simp
      · intro r hr
        rw [hr, Slice.eq_iff, ho'.2, ho1'.2]
        exact eq_comm

/-- `r` is the first place at or after `pos` that has the text
`l[start..start + len]`, and a `$`. -/
def First (l : List U8) (start len pos : Nat) : Option Usize → Prop
  | some p => pos ≤ p.val ∧ byteAt l p.val = 36#u8 ∧
      (l.drop p.val).take len = (l.drop start).take len ∧
      ∀ i, pos ≤ i → i < p.val → byteAt l i = 36#u8 →
        (l.drop i).take len ≠ (l.drop start).take len
  | none => ∀ i, pos ≤ i → i < l.length → byteAt l i = 36#u8 →
      (l.drop i).take len ≠ (l.drop start).take len

/-- It is not at `pos`. -/
theorem First.next {l : List U8} {start len pos : Nat} {r : Option Usize}
    (hno : byteAt l pos = 36#u8 → (l.drop pos).take len ≠ (l.drop start).take len)
    (h : First l start len (pos + 1) r) : First l start len pos r := by
  cases r with
  | some p =>
    obtain ⟨h1, h2, h3, h4⟩ := h
    refine ⟨by omega, h2, h3, fun i hi hi' h36 => ?_⟩
    rcases Nat.eq_or_lt_of_le hi with rfl | hi
    · exact hno h36
    · exact h4 i (by omega) hi' h36
  | none =>
    intro i hi hi' h36
    rcases Nat.eq_or_lt_of_le hi with rfl | hi
    · exact hno h36
    · exact h i (by omega) hi' h36

/-- `dollar::delimiter_at`'s loop -/
theorem delimiter_at_loop_spec (s : Slice U8) (start len pos : Usize)
    (hs : s.val.length ≤ 2 ^ 30) (ha : start.val + len.val ≤ s.val.length) :
    dollar.delimiter_at_loop pos s start len
      ⦃ r => First s.val start.val len.val pos.val r ⦄ := by
  unfold dollar.delimiter_at_loop
  by_cases hlt : pos.val < s.val.length
  · reads [getElem?_eq_byteAt hlt]
    split
    · next hb =>
      step with same_bytes_spec s start pos len hs ha (by omega) as ⟨b1, hb1⟩
      split
      · next hb2 =>
        rw [WP.spec_ok]
        exact ⟨le_refl _, hb, hb1.1 hb2, fun i hi hi' => by omega⟩
      · next hb2 =>
        step as ⟨pos1, hp1⟩
        apply WP.spec_mono (delimiter_at_loop_spec s start len pos1 hs ha)
        intro r hr
        rw [hp1] at hr
        exact hr.next fun _ h => hb2 (hb1.2 h)
    · next hb =>
      step as ⟨pos1, hp1⟩
      apply WP.spec_mono (delimiter_at_loop_spec s start len pos1 hs ha)
      intro r hr
      rw [hp1] at hr
      exact hr.next fun h => absurd h hb
  · reads [List.getElem?_eq_none (show s.val.length ≤ pos.val by omega)]
    rw [WP.spec_ok]
    intro i hi hi'
    omega
termination_by s.val.length - pos.val
decreasing_by all_goals scalar_decr_tac

theorem max_literal_len : ∃ m, MAX_LITERAL_LEN = ok m ∧ m.val = maxLiteral := by
  unfold MAX_LITERAL_LEN
  apply ok_of_spec
  have h : (1#usize <<< 29#i32 : Result Usize) ⦃ n => n.val = 2 ^ 29 ⦄ := by
    refine WP.spec_mono (Usize.ShiftLeft_IScalar_spec 1#usize 29#i32 (by decide) ?_) ?_
    · have := System.Platform.numBits_eq; scalar_tac
    · rintro n ⟨h, -⟩
      rw [h, show (29#i32).toNat = 29 from rfl, Nat.shiftLeft_eq, Nat.mod_eq_of_lt]
      · rfl
      · show 1 * 2 ^ 29 < Usize.size
        have : U32.max ≤ Usize.max := by scalar_tac
        scalar_tac
  obtain ⟨i, h1, hi⟩ := ok_of_spec h
  rw [h1, bind_ok]
  step as ⟨j, hj⟩
  rw [hj, hi]; rfl

end Dollar

/-- `Lexer::lex_dollar` -/
theorem lex_dollar_spec (self : lexer.Lexer) (start : Usize) (sink : token.Sink)
    (hi : Input (text self)) (h0 : byteAt (text self) start.val = 36#u8) :
    dollar.Lexer.lex_dollar self start
      ⦃ (r, self') => Lexes self start.val sink r self' sink ⦄ := by
  have hlen := hi.len
  have hlt := lt_of_byteAt_ne (l := text self) (i := start.val) (by rw [h0]; decide)
  unfold dollar.Lexer.lex_dollar
  rw [bytes_eq, bind_ok]
  step as ⟨i, hi1⟩
  reads [Classes.is_ascii_digit_eq]
  split
  · next hd => exact lex_param_spec self start sink hi h0 (by rw [← hi1]; exact hd)
  next hd =>
  have h1 : decdigit.has (byteAt (text self) (start.val + 1)) = false := by
    rw [← hi1]; simpa using hd
  unfold text at *
  step with Dollar.dolq_tag_end_spec (strBytes self.src) i (by omega) as ⟨e, he⟩
  rw [hi1] at he
  have hge := Dollar.le_tagEnd (strBytes self.src).val (start.val + 1)
  split
  · -- No closing `$`
    next h2 =>
    have h2 : byteAt (strBytes self.src).val (Dollar.tagEnd (strBytes self.src).val
      (start.val + 1)) ≠ 36#u8 := by rw [← he]; simpa using h2
    have ha := Dollar.answers_dollar (c := ctx self) h0 h1 h2
    unfold lexer.Lexer.simple
    simp only [Std.bind_assoc]
    step as ⟨p, hp⟩
    rw [show start.val + 1 = p.val from hp.symm] at ha
    exact Lexes.tok_spec ha (by omega) (by omega) (by omega) trivial
  · next h2 =>
    have h2 : byteAt (strBytes self.src).val (Dollar.tagEnd (strBytes self.src).val
      (start.val + 1)) = 36#u8 := by
      rw [← he]; simpa only [bne_iff_ne, ne_eq, not_not] using h2
    have hlt2 := lt_of_byteAt_ne (l := (strBytes self.src).val) (i := e.val)
      (by rw [he, h2]; decide)
    step as ⟨body, hbody⟩
    step as ⟨len, hl⟩
    obtain ⟨m, hm, hm'⟩ := Dollar.max_literal_len
    unfold dollar.delimiter_at
    step with Dollar.delimiter_at_loop_spec (strBytes self.src) start len body (by omega)
      (by omega) as ⟨o, ho⟩
    have hb' : Dollar.tagEnd (strBytes self.src).val (start.val + 1) + 1 = body.val := by omega
    have hl' : body.val - start.val = len.val := by omega
    cases o with
    | none =>
      simp only at ho ⊢
      have ha := Dollar.answers_unterminated (c := ctx self) h0 h1 h2
        (by simp only [hb', hl']; exact ho)
      simp only [hb', ← hm'] at ha
      step as ⟨n, hn⟩
      rw [hm, bind_ok]
      split
      · next hgt =>
        rw [ite_eq_right (by scalar_tac)] at ha
        rw [diag.literal_too_long, bind_ok, WP.spec_ok]
        exact Lexes.err ha
      · next hgt =>
        rw [ite_eq_left (by scalar_tac)] at ha
        rw [L787_eq, bind_ok, Lexer.yyerror_eq _ _ _ _ _ (by omega) (by simp; omega), bind_ok,
          WP.spec_ok]
        exact Lexes.err (by simpa using ha)
    | some stop =>
      simp only at ho ⊢
      obtain ⟨h3, h4, h5, h6⟩ := ho
      have hlt3 := lt_of_byteAt_ne (l := (strBytes self.src).val) (i := stop.val)
        (by rw [h4]; decide)
      have hfit : stop.val + len.val ≤ (strBytes self.src).val.length := by
        have := congrArg List.length h5
        simp only [List.length_take, List.length_drop] at this; omega
      have ha := Dollar.answers_string (c := ctx self) (stop := stop.val) h0 h1 h2
        (by simp only [hb']; exact h3) h4 (by simp only [hb', hl']; exact h5)
        (by simp only [hb', hl']; exact h6)
      simp only [hb', hl', ← hm'] at ha
      step as ⟨n, hn⟩
      rw [hm, bind_ok]
      split
      · next hgt =>
        rw [ite_eq_right (by scalar_tac)] at ha
        rw [diag.literal_too_long, bind_ok, WP.spec_ok]
        exact Lexes.err ha
      · next hgt =>
        rw [ite_eq_left (by scalar_tac)] at ha
        obtain ⟨hv, hv'⟩ := valOf_source (buf := sink.buf.val) (src := (strBytes self.src).val)
          (start := body) (e := stop) (l := n) (by omega) h3 (by omega) hn
        step as ⟨p, hp⟩
        rw [← hp] at ha
        rw [show pg_grammar_tables.pg18.tok.SCONST = 261#u16 by
          unfold pg_grammar_tables.pg18.tok.SCONST; rfl]
        exact Lexes.tok_spec (by rw [hv]; exact ha) (by omega) (by omega) (by omega) hv'

end ScanL
