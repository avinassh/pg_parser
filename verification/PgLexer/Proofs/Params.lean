/-
`params.rs`: `$` and digits.
-/
import PgLexer.Proofs.Numbers
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL
namespace Params
open Numbers

variable {src : List U8}

/-! ### The automaton after `$1` -/

theorem digit_state : ∀ c, decdigit.has c = true →
    Start.initial.after [36, c.val] = Start.initial.after [36, 49] := by each_byte

theorem digit_accept : (Start.initial.after [36, 49]).accept = some 23 := by decide +kernel

theorem digit_loop : ∀ c, decdigit.has c = true →
    (Start.initial.after [36, 49]).next c.val = Start.initial.after [36, 49] := by each_byte

theorem digit_junk : ∀ c, ident_start.has c = true →
    (Start.initial.after [36, 49]).next c.val = Start.initial.after [36, 49, 97] := by each_byte

theorem digit_dies : ∀ c, ident_start.has c = false → decdigit.has c = false →
    (Start.initial.after [36, 49]).next c.val = [] := by each_byte

theorem junk_loop : loops [Start.initial.after [36, 49, 97]] ident_cont.has 24 = true := by
  decide +kernel

/-- The end of the digits after the `$` at `i`. -/
def digitsEnd (src : List U8) (i : Nat) : Nat := i + 1 + span decdigit.has (src.drop (i + 1))

theorem digitsEnd_stop (i : Nat) : decdigit.has (byteAt src (digitsEnd src i)) = false := by
  by_cases h : digitsEnd src i < src.length
  · exact byteAt_span h
  · rw [byteAt_of_le (by omega)]; exact dec_zero

theorem digitsEnd_le {i : Nat} (h : i + 1 ≤ src.length) : digitsEnd src i ≤ src.length :=
  add_span_le _ h

theorem lt_digitsEnd {i : Nat} (h : decdigit.has (byteAt src (i + 1)) = true) :
    i + 1 < digitsEnd src i := by
  have hlt := lt_of_byteAt_ne (l := src) (i := i + 1) (by
    intro e; rw [e, dec_zero] at h; cases h)
  unfold digitsEnd; rw [span_drop hlt, h]; simp

/-- Digits without a `_` after them. -/
theorem sepEnd_span {q : Nat} (h : byteAt src (q + span decdigit.has (src.drop q)) ≠ 95#u8) :
    sepEnd decdigit.has src q = q + span decdigit.has (src.drop q) := by
  induction q using sepEnd_induct (src := src) dec_zero with
  | digit q hq hd heq ih =>
    rw [span_drop hq, hd] at h ⊢
    simp only [ite_true] at h ⊢
    rw [show q + (span decdigit.has (src.drop (q + 1)) + 1) =
      q + 1 + span decdigit.has (src.drop (q + 1)) by omega] at h ⊢
    rw [heq, ih h]
  | under q hq hd h1 h2 heq ih =>
    rw [span_drop_eq_zero (fun _ => by simpa using hd)] at h; exact absurd h1 h
  | stop q hd h2 heq =>
    rw [heq, span_drop_eq_zero (fun _ => by simpa using hd)]; rfl

theorem choice_param {i : Nat} (h0 : byteAt src i = 36#u8)
    (h1 : decdigit.has (byteAt src (i + 1)) = true) :
    choice .initial src i = some (if ident_start.has (byteAt src (digitsEnd src i)) then
      (24, identEnd src (digitsEnd src i + 1) - i) else (23, digitsEnd src i - i)) := by
  have hn : byteAt src (i + 1) ≠ 0#u8 := by intro e; rw [e, dec_zero] at h1; cases h1
  have hs := digitsEnd_stop (src := src) i
  rw [choice, scan_byte h0 (by decide), scan_byte rfl hn]
  simp only [List.nil_append, List.cons_append, show (36#u8).val = 36 from rfl]
  rw [digit_state _ h1, show i + 1 + 1 = i + 2 from rfl]
  rw [scan_while decdigit.has digit_accept digit_loop _ none, List.drop_drop]
  have hd : i + 2 + span decdigit.has (src.drop (i + 2)) = digitsEnd src i := by
    unfold digitsEnd
    rw [span_drop (lt_of_byteAt_ne hn), h1]; simp only [ite_true, Nat.add_assoc, Nat.reduceAdd]; omega
  rw [hd, show 0 + 1 + 1 + span decdigit.has (src.drop (i + 2)) = digitsEnd src i - i by omega]
  have hle : i < digitsEnd src i := by omega
  by_cases hlt : digitsEnd src i < src.length
  · rw [scan_byte_in hlt, digit_accept]
    split
    · next hj =>
      rw [digit_junk _ hj, scan_of_loops junk_loop (by simp)]
      unfold identEnd; congr 2; omega
    · next hj =>
      rw [digit_dies _ (by simpa using hj) hs, scan_nil_alive]; rfl
  · rw [List.drop_eq_nil_of_le (by omega), scan, digit_accept, byteAt_of_le (by omega),
      ite_eq_right (by decide)]; rfl

/-! ### The Rust functions -/

theorem decdigits_end_loop_spec (s : Slice U8) (p : Usize) :
    params.decdigits_end_loop s p ⦃ r => r.val = p.val + span decdigit.has (s.val.drop p.val) ⦄ := by
  unfold params.decdigits_end_loop
  reads [Classes.is_ascii_digit_eq]
  split
  · next h =>
    have hlt := lt_of_byteAt_ne (l := s.val) (i := p.val) (by
      intro e; rw [e, dec_zero] at h; cases h)
    step as ⟨p1, h1⟩
    apply WP.spec_mono (decdigits_end_loop_spec s p1)
    intro r hr
    rw [hr, h1, span_drop hlt, h]; simp only [ite_true]; omega
  · next h => rw [WP.spec_ok, span_drop_eq_zero (fun _ => by simpa using h)]; rfl
termination_by s.val.length - p.val
decreasing_by scalar_decr_tac

theorem PARAM_eq : pg_grammar_tables.pg18.tok.PARAM = 267#u16 := by
  unfold pg_grammar_tables.pg18.tok.PARAM; rfl

end Params

/-- `Lexer::lex_param` -/
theorem lex_param_spec (self : lexer.Lexer) (start : Usize) (sink : token.Sink)
    (hi : Input (text self)) (h0 : byteAt (text self) start.val = 36#u8)
    (h1 : decdigit.has (byteAt (text self) (start.val + 1)) = true) :
    params.Lexer.lex_param self start
      ⦃ (r, self') => Lexes self start.val sink r self' sink ⦄ := by
  unfold text at *
  have hlen := hi.len
  have hch := Params.choice_param h0 h1
  have hlt := lt_of_byteAt_ne (l := (strBytes self.src).val) (i := start.val + 1) (by
    intro e; rw [e, Numbers.dec_zero] at h1; cases h1)
  have hd1 := Params.lt_digitsEnd h1
  have hd2 := Params.digitsEnd_le (src := (strBytes self.src).val) (i := start.val) (by omega)
  unfold params.Lexer.lex_param
  rw [bytes_eq, bind_ok]
  step as ⟨i, hi1⟩
  step with Params.decdigits_end_loop_spec as ⟨d, hd⟩
  have hd : d.val = Params.digitsEnd (strBytes self.src).val start.val := by
    rw [hd, hi1]; rfl
  rw [← hd] at hch hd1 hd2
  reads [Classes.is_ident_start_eq]
  split
  · next hj =>
    -- {param_junk}
    rw [ite_eq_left hj] at hch
    have hdlt := lt_of_byteAt_ne (l := (strBytes self.src).val) (i := d.val) (by
      intro e; rw [e] at hj; exact absurd hj (by decide))
    step as ⟨i2, hi2⟩
    step with Numbers.ident_cont_end_loop_spec as ⟨e, he⟩
    rw [hi2] at he
    have he1 : d.val + 1 ≤ e.val := by rw [he]; exact Numbers.le_identEnd _ _
    have he2 : e.val ≤ (strBytes self.src).val.length := by
      rw [he]; exact Numbers.identEnd_le (by omega)
    rw [← he] at hch
    rw [L1007_eq, bind_ok, Lexer.yyerror_eq _ _ _ _ _ (by omega) (by omega), bind_ok, WP.spec_ok]
    refine Lexes.err (Numbers.answers (c := ctx self) (p := .param_junk) hch rfl (by omega) ?_)
    intro st hp hn
    rw [initialAction, yyerror, St.raise]
    simp only [St.set_yylloc, hp, hn]; rfl
  · next hj =>
    -- {param}
    rw [ite_eq_right hj] at hch
    obtain ⟨o, t, g1, g2, g3⟩ := Numbers.get_range (strBytes self.src) i d (by omega) hd2
    have h95 : byteAt (strBytes self.src).val d.val ≠ 95#u8 := by
      intro e; rw [e] at hj; exact hj (by decide)
    have hdec : Numbers.IsDecimal t.val := by
      rw [g3, hi1]
      refine Numbers.isDecimal_slice h1 ?_ hd2
      have hs := Params.sepEnd_span (src := (strBytes self.src).val) (q := start.val + 1) (by
        rw [hd] at h95; exact h95)
      rw [Numbers.sepEnd_eq Numbers.dec_zero, ite_eq_left h1] at hs
      rw [hs, hd]; rfl
    obtain ⟨v, v1, v2⟩ := ok_of_spec (Numbers.integer_value_spec t (.inl hdec))
    simp only [g1, g2, v1, bind_ok]
    have hw : (slice (strBytes self.src).val start.val d.val).drop 1 = t.val := by
      rw [slice_cons (by omega) hd2, g3, hi1]; rfl
    have act : ∀ st : St, initialAction (ctx self) st start.val .param
        (slice (strBytes self.src).val start.val d.val) =
        some (match v.map (·.val) with
          | none => yyerror (ctx self) (st.set_yylloc start.val) 1001
              (toStr "parameter number too large")
          | some val => (st.set_yylloc start.val).ret 267#u16 (.int val)) := by
      intro st; rw [initialAction, hw, ← v2]; rfl
    cases v with
    | none =>
      rw [L1001_eq, bind_ok, Lexer.yyerror_eq _ _ _ _ _ (by omega) (by omega), bind_ok, WP.spec_ok]
      refine Lexes.err (Numbers.answers (c := ctx self) (p := .param) hch rfl (by omega) ?_)
      intro st hp hn
      rw [act]
      simp only [Option.map_none, yyerror, St.raise, St.set_yylloc, hp, hn]; rfl
    | some v =>
      refine Lexes.tok_spec
        (Numbers.answers (c := ctx self) (p := .param) hch rfl (by omega) ?_) (by omega) (by omega)
        hd2 trivial
      intro st hp hn
      rw [act]
      simp only [Option.map_some, St.ret, St.set_yylloc, hp, hn, Params.PARAM_eq]; rfl

end ScanL
