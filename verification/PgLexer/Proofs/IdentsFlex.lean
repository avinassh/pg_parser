/-
What flex chooses at an identifier, at a quoted identifier, and inside one.
-/
import PgLexer.Proofs.Token
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL

/-- The letter at `i` does not start a string, nor `U&`. -/
structure PlainIdent (src : List U8) (i : Nat) : Prop where
  start : ident_start.has (byteAt src i) = true
  quote : byteAt src i ∈ [98#u8, 66#u8, 120#u8, 88#u8, 101#u8, 69#u8, 110#u8, 78#u8] →
    byteAt src (i + 1) ≠ 39#u8
  amp : byteAt src i ∈ [117#u8, 85#u8] → byteAt src (i + 1) ≠ 38#u8

namespace Idents

variable {src : List U8} {i : Nat}

/-- The byte that makes something else than an identifier of the letter `n`:
a quote after `b`, `x`, `e` and `n`, an ampersand after `u`. After the other
letters no byte does, and this is 256. -/
def notAfter (n : Nat) : Nat :=
  if n ∈ [98, 66, 120, 88, 101, 69, 110, 78] then 39 else if n ∈ [117, 85] then 38 else 256

/-- The letters whose states differ. -/
def firsts : List Nat := [97, 98, 120, 101, 110, 117]

/-- Each letter that can start an identifier leads to the state of one of
`firsts`, with the same byte to avoid. From there, a byte that can go on an
identifier leads to one state, and every other byte but that one to none. -/
theorem states :
    ((List.range 256).all fun n => !ident_start.has ⟨BitVec.ofNat 8 n⟩ ||
      firsts.any fun m => notAfter m == notAfter n &&
        Start.initial.after [m] == Start.initial.after [n]) = true ∧
    (firsts.all fun m => (Start.initial.after [m]).accept == some 39 &&
      enters .initial [m] ident_cont.has [Start.initial.after [97, 97]] &&
      dies .initial [m] (fun b => !ident_cont.has b && b.val != notAfter m)) = true ∧
    loops [Start.initial.after [97, 97]] ident_cont.has 39 = true ∧
    -- `U&`
    Start.initial.after [85] = Start.initial.after [117] ∧
    (Start.initial.after [117, 38]).accept = some 12 ∧
    dies .initial [117, 38] (fun b => b.val != 39 && b.val != 34) = true ∧
    (Start.initial.after [117, 38, 34]).accept = some 11 ∧
    dies .initial [117, 38, 34] (fun _ => true) = true ∧
    -- `"`
    (Start.initial.after [34]).accept = some 10 ∧
    dies .initial [34] (fun _ => true) = true := by
  decide +kernel

theorem _root_.ScanL.PlainIdent.not_after (h : PlainIdent src i) :
    (byteAt src (i + 1)).val ≠ notAfter (byteAt src i).val := by
  have e : ∀ {b c : U8}, b.val = c.val → b = c := fun h => UScalar.eq_of_val_eq h
  unfold notAfter
  split
  · next h1 =>
    intro h2
    refine h.quote ?_ (e (c := 39#u8) h2)
    simp only [List.mem_cons, List.not_mem_nil, or_false] at h1 ⊢
    rcases h1 with h1 | h1 | h1 | h1 | h1 | h1 | h1 | h1
    · exact .inl (e (c := 98#u8) h1)
    · exact .inr (.inl (e (c := 66#u8) h1))
    · exact .inr (.inr (.inl (e (c := 120#u8) h1)))
    · exact .inr (.inr (.inr (.inl (e (c := 88#u8) h1))))
    · exact .inr (.inr (.inr (.inr (.inl (e (c := 101#u8) h1)))))
    · exact .inr (.inr (.inr (.inr (.inr (.inl (e (c := 69#u8) h1))))))
    · exact .inr (.inr (.inr (.inr (.inr (.inr (.inl (e (c := 110#u8) h1)))))))
    · exact .inr (.inr (.inr (.inr (.inr (.inr (.inr (e (c := 78#u8) h1)))))))
  split
  · next h1 =>
    intro h2
    refine h.amp ?_ (e (c := 38#u8) h2)
    simp only [List.mem_cons, List.not_mem_nil, or_false] at h1 ⊢
    rcases h1 with h1 | h1
    · exact .inl (e (c := 117#u8) h1)
    · exact .inr (e (c := 85#u8) h1)
  · scalar_tac

theorem start_ne_zero {b : U8} (h : ident_start.has b = true) : b ≠ 0#u8 := by
  rintro rfl; exact absurd h (by decide)

/-- `{identifier}`, to the first byte that cannot go on it. -/
theorem choice_ident (h : PlainIdent src i) :
    choice .initial src i = some (39, 1 + span ident_cont.has (src.drop (i + 1))) := by
  obtain ⟨h1, h2, h3, -⟩ := states
  simp only [List.all_eq_true] at h1 h2
  have h1 := h1 (byteAt src i).val (by simp [List.mem_range]; scalar_tac)
  rw [Classes.ofNat_val, h.start] at h1
  simp only [Bool.not_true, Bool.false_or, List.any_eq_true, Bool.and_eq_true, beq_iff_eq] at h1
  obtain ⟨m, hm, hx, hs⟩ := h1
  have h2 := h2 m hm
  simp only [Bool.and_eq_true, beq_iff_eq] at h2
  obtain ⟨⟨ha, hin⟩, hout⟩ := h2
  have hne := h.not_after
  rw [choice, scan_byte rfl (start_ne_zero h.start), List.nil_append, ← hs]
  by_cases hc : ident_cont.has (byteAt src (i + 1)) = true
  · have hlt : i + 1 < src.length := lt_of_byteAt_ne (by
      intro h0; rw [h0] at hc; exact absurd hc (by decide))
    rw [scan_byte_in hlt, after_next, scan_of_loops h3 (mem_of_enters hin hc), span_drop hlt, hc]
    simp only [ite_true, Option.some.injEq, Prod.mk.injEq, true_and]; omega
  · have hc : ident_cont.has (byteAt src (i + 1)) = false := by simpa using hc
    rw [scan_dies hout (fun _ => by simp [hc, hx, hne]), ha, span_drop_eq_zero (fun _ => hc)]
    rfl

/-- The state after `u` or `U`. -/
theorem after_u {b : U8} (h : b ∈ [117#u8, 85#u8]) :
    Start.initial.after [b.val] = Start.initial.after [117] := by
  obtain ⟨-, -, -, h1, -⟩ := states
  simp only [List.mem_cons, List.not_mem_nil, or_false] at h
  rcases h with rfl | rfl
  · rfl
  · exact h1

theorem u_ne_zero {b : U8} (h : b ∈ [117#u8, 85#u8]) : b ≠ 0#u8 := by
  rintro rfl; exact absurd h (by decide)

/-- After `U&`. -/
theorem scan_u_amp (h0 : byteAt src i ∈ [117#u8, 85#u8]) (h1 : byteAt src (i + 1) = 38#u8) :
    ∃ best, choice .initial src i = scan (Start.initial.after [117, 38]) best 2 (src.drop (i + 2)) := by
  rw [choice, scan_byte rfl (u_ne_zero h0), List.nil_append, after_u h0, scan_byte h1 (by decide)]
  exact ⟨_, rfl⟩

/-- `{xufailed}`: `U&` before anything but a quote of either kind. -/
theorem choice_xufailed (h0 : byteAt src i ∈ [117#u8, 85#u8]) (h1 : byteAt src (i + 1) = 38#u8)
    (h2 : byteAt src (i + 2) ≠ 39#u8) (h3 : byteAt src (i + 2) ≠ 34#u8) :
    choice .initial src i = some (12, 2) := by
  obtain ⟨-, -, -, -, ha, hd, -⟩ := states
  obtain ⟨best, h⟩ := scan_u_amp h0 h1
  have h2 : (byteAt src (i + 2)).val ≠ 39 := fun h => h2 (UScalar.eq_of_val_eq h)
  have h3 : (byteAt src (i + 2)).val ≠ 34 := fun h => h3 (UScalar.eq_of_val_eq h)
  rw [h, scan_dies hd (fun _ => by simp [h2, h3]), ha]
  rfl

/-- `{xuistart}` -/
theorem choice_xuistart (h0 : byteAt src i ∈ [117#u8, 85#u8]) (h1 : byteAt src (i + 1) = 38#u8)
    (h2 : byteAt src (i + 2) = 34#u8) : choice .initial src i = some (11, 3) := by
  obtain ⟨-, -, -, -, -, -, ha, hd, -⟩ := states
  obtain ⟨best, h⟩ := scan_u_amp h0 h1
  rw [h, scan_byte h2 (by decide)]
  show scan (Start.initial.after [117, 38, 34]) _ _ _ = _
  rw [scan_dies hd (fun _ => rfl), ha]
  rfl

/-- `{xdstart}` -/
theorem choice_xdstart (h0 : byteAt src i = 34#u8) : choice .initial src i = some (10, 1) := by
  obtain ⟨-, -, -, -, -, -, -, -, ha, hd⟩ := states
  rw [choice, scan_byte h0 (by decide)]
  show scan (Start.initial.after [34]) _ _ _ = _
  rw [scan_dies hd (fun _ => rfl), ha]
  rfl

/-! ### Inside a quoted identifier -/

/-- Is it a quote? -/
def noQuote (b : U8) : Bool := b != 34#u8

/-- The start conditions of `"..."` and `U&"..."`, whose rules have the same
patterns. -/
def body (unicode : Bool) : Start := if unicode then .xui else .xd

theorem body_states (u : Bool) :
    (((body u).after [34, 34]).accept = some 1 ∧ dies (body u) [34, 34] (fun _ => true) = true) ∧
    (((body u).after [34]).accept = some 0 ∧ dies (body u) [34] noQuote = true) ∧
    enters (body u) [] noQuote [(body u).after [97], (body u).after [97, 97]] = true ∧
    loops [(body u).after [97], (body u).after [97, 97]] noQuote 2 = true := by
  revert u; decide +kernel

variable {u : Bool}

/-- `{xddouble}` -/
theorem choice_double (h0 : byteAt src i = 34#u8) (h1 : byteAt src (i + 1) = 34#u8) :
    choice (body u) src i = some (1, 2) := by
  obtain ⟨⟨ha, hd⟩, -⟩ := body_states u
  rw [choice, scan_byte h0 (by decide), scan_byte h1 (by decide)]
  show scan ((body u).after [34, 34]) _ _ _ = _
  rw [scan_dies hd (fun _ => rfl), ha]
  rfl

/-- `{xdstop}`, or `{dquote}` -/
theorem choice_stop (h0 : byteAt src i = 34#u8) (h1 : byteAt src (i + 1) ≠ 34#u8) :
    choice (body u) src i = some (0, 1) := by
  obtain ⟨-, ⟨ha, hd⟩, -⟩ := body_states u
  rw [choice, scan_byte h0 (by decide)]
  show scan ((body u).after [34]) _ _ _ = _
  rw [scan_dies hd (fun _ => by simpa [noQuote] using h1), ha]
  rfl

/-- `{xdinside}` -/
theorem choice_inside (hlt : i < src.length) (h0 : byteAt src i ≠ 34#u8) :
    choice (body u) src i = some (2, 1 + span noQuote (src.drop (i + 1))) := by
  obtain ⟨-, -, hin, hl⟩ := body_states u
  rw [choice, scan_byte_in hlt, after_next,
    scan_of_loops hl (mem_of_enters hin (by simpa [noQuote] using h0))]

end Idents

end ScanL
