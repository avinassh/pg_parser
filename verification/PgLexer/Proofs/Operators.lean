/-
`operators.rs`: the fixed two-character tokens, `{self}` among them, and
`{operator}` with what its action cuts off.
-/
import PgLexer.Proofs.Token
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL

/-! ### What flex chooses -/

variable {src : List U8} {i : Nat}

/-- The token of a run of operator characters that has a rule of its own: the
rule, and the code. -/
def fixedOf : List U8 → Option (Nat × Pat × U16)
  | [a] => if self.has a then some (21, .self, ⟨BitVec.ofNat 16 a.val⟩) else none
  | [a, b] =>
    if a = 61#u8 ∧ b = 62#u8 then some (16, .equals_greater, 271#u16)
    else if a = 60#u8 ∧ b = 61#u8 then some (17, .less_equals, 272#u16)
    else if a = 62#u8 ∧ b = 61#u8 then some (18, .greater_equals, 273#u16)
    else if a = 60#u8 ∧ b = 62#u8 then some (19, .less_greater, 274#u16)
    else if a = 33#u8 ∧ b = 61#u8 then some (20, .not_equals, 274#u16)
    else none
  | _ => none

/-- The number of the rule that matches a run of operator characters. -/
def operatorRule (w : List U8) : Nat := ((fixedOf w).map (·.1)).getD 22

/-- The states after two operator characters that start no comment. -/
def twoOps : List Alive :=
  [[43, 43], [61, 62], [60, 61], [62, 61], [60, 62], [33, 61]].map Start.initial.after

/-- After one or two operator characters, the rule that matches is
`operatorRule`, and only operator characters go on. -/
theorem operator_states :
    ((List.range 256).all fun m =>
      let a : U8 := ⟨BitVec.ofNat 8 m⟩
      !op_chars.has a ||
        ((Start.initial.after [m]).accept == some (operatorRule [a]) &&
         dies .initial [m] (fun b => !op_chars.has b) &&
         (List.range 256).all fun n =>
           let b : U8 := ⟨BitVec.ofNat 8 n⟩
           !op_chars.has b || (m == 45 && n == 45) || (m == 47 && n == 42) ||
             ((Start.initial.after [m, n]).accept == some (operatorRule [a, b]) &&
              twoOps.contains (Start.initial.after [m, n])))) = true := by
  decide +kernel

/-- After three, `{operator}` goes round its loop. -/
theorem operator_loop : loops [Start.initial.after [43, 43, 43]] op_chars.has 22 = true := by
  decide +kernel

theorem twoOps_next :
    (twoOps.all fun a => (List.range 256).all fun n =>
      if op_chars.has ⟨BitVec.ofNat 8 n⟩ then a.next n == Start.initial.after [43, 43, 43]
      else (a.next n).isEmpty) = true := by
  decide +kernel

theorem op_ne_zero {b : U8} (h : op_chars.has b = true) : b ≠ 0#u8 := by
  rintro rfl; exact absurd h (by decide)

/-- A run of operator characters that starts no comment. -/
theorem choice_operator (h0 : op_chars.has (byteAt src i) = true) (hc : NoBlank src i) :
    let n := span op_chars.has (src.drop i)
    choice .initial src i = some (operatorRule ((src.drop i).take n), n) := by
  have key := operator_states
  simp only [List.all_eq_true] at key
  have k1 := key (byteAt src i).val (by simp [List.mem_range]; scalar_tac)
  simp only [Classes.ofNat_val, h0, Bool.not_true, Bool.false_or, Bool.and_eq_true, beq_iff_eq,
    List.all_eq_true] at k1
  obtain ⟨⟨a1, d1⟩, k2⟩ := k1
  have hlt := lt_of_byteAt_ne (op_ne_zero h0)
  rw [choice, scan_byte rfl (op_ne_zero h0), span_drop hlt, h0]
  simp only [ite_true, List.nil_append]
  rw [drop_eq_cons hlt, List.take_succ_cons]
  by_cases h1 : op_chars.has (byteAt src (i + 1)) = true
  · -- Two at least
    have hlt1 := lt_of_byteAt_ne (op_ne_zero h1)
    have k2 := k2 (byteAt src (i + 1)).val (by simp [List.mem_range]; scalar_tac)
    simp only [Classes.ofNat_val, h1, Bool.not_true, Bool.false_or, Bool.or_eq_true,
      Bool.and_eq_true, beq_iff_eq] at k2
    have e1 : ∀ {b c : U8}, b.val = c.val → b = c := fun h => UScalar.eq_of_val_eq h
    rcases k2 with (⟨x, y⟩ | ⟨x, y⟩) | ⟨a2, m2⟩
    · exact absurd ⟨e1 (c := 45#u8) x, e1 (c := 45#u8) y⟩ hc.line
    · exact absurd ⟨e1 (c := 47#u8) x, e1 (c := 42#u8) y⟩ hc.comment
    rw [scan_byte rfl (op_ne_zero h1), span_drop hlt1, h1]
    simp only [ite_true, List.cons_append, List.nil_append]
    rw [drop_eq_cons hlt1, List.take_succ_cons]
    have key2 := twoOps_next
    simp only [List.all_eq_true, List.contains_iff_mem] at key2 m2
    have k3 := key2 _ m2 (byteAt src (i + 2)).val (by simp [List.mem_range]; scalar_tac)
    simp only [Classes.ofNat_val] at k3
    by_cases h2 : op_chars.has (byteAt src (i + 2)) = true
    · -- Three at least
      have hlt2 := lt_of_byteAt_ne (op_ne_zero h2)
      simp only [h2, ite_true, beq_iff_eq] at k3
      rw [scan_byte_in hlt2, k3, scan_of_loops operator_loop (by simp), span_drop hlt2, h2]
      simp only [ite_true]
      rw [drop_eq_cons hlt2, List.take_succ_cons]
      simp [operatorRule, fixedOf]; omega
    · simp only [h2, Bool.false_eq_true, ite_false, List.isEmpty_iff] at k3
      have hs : span op_chars.has (src.drop (i + 1 + 1)) = 0 :=
        span_drop_eq_zero (fun _ => by simpa using h2)
      rw [hs]
      by_cases hl : i + 2 < src.length
      · rw [scan_byte_in hl, k3, scan_nil_alive, a2]; simp
      · rw [List.drop_eq_nil_of_le (by omega), scan, a2]; simp
  · have hs : span op_chars.has (src.drop (i + 1)) = 0 :=
      span_drop_eq_zero (fun _ => by simpa using h1)
    rw [hs, scan_dies d1 (fun _ => by simpa using h1), a1]; simp

/-! ### The action's functions -/

/-- The first `/*` or `--`, or the length: `slashstar` and `dashdash` of
scan.l L894-L909. -/
def firstComment (text : List U8) : Nat :=
  match strstr2 47 42 text, strstr2 45 45 text with
  | some a, some b => min a b
  | some a, none => a
  | none, some b => b
  | none, none => text.length

def isComment (a b : U8) : Prop := (a = 47#u8 ∧ b = 42#u8) ∨ (a = 45#u8 ∧ b = 45#u8)

instance (a b : U8) : Decidable (isComment a b) := by unfold isComment; infer_instance

theorem firstComment_cons (a b : U8) (w : List U8) :
    firstComment (a :: b :: w) = if isComment a b then 0 else firstComment (b :: w) + 1 := by
  have e1 : ∀ x : U8, x.val = 47 ↔ x = 47#u8 := fun x => val_eq (b := 47#u8)
  have e2 : ∀ x : U8, x.val = 42 ↔ x = 42#u8 := fun x => val_eq (b := 42#u8)
  have e3 : ∀ x : U8, x.val = 45 ↔ x = 45#u8 := fun x => val_eq (b := 45#u8)
  unfold firstComment
  simp only [strstr2, e1, e2, e3, isComment]
  by_cases h1 : a = 47#u8 ∧ b = 42#u8
  · simp only [h1, and_self, ite_true, true_or]
    cases strstr2 45 45 (42#u8 :: w) <;> simp
  · by_cases h2 : a = 45#u8 ∧ b = 45#u8
    · simp only [h2, and_self, ite_true, or_true]
      cases strstr2 47 42 (45#u8 :: w) <;> simp
    · simp only [h1, h2, ite_false, or_self]
      cases strstr2 47 42 (b :: w) <;> cases strstr2 45 45 (b :: w) <;> simp

theorem firstComment_short {w : List U8} (h : w.length < 2) : firstComment w = w.length := by
  match w, h with
  | [], _ => rfl
  | [_], _ => rfl

theorem firstComment_le (w : List U8) : firstComment w ≤ w.length := by
  induction w with
  | nil => exact Nat.le_refl _
  | cons a w ih =>
    match w, ih with
    | [], _ => exact Nat.le_refl _
    | b :: w, ih => rw [firstComment_cons]; split <;> simp_all

/-- `operators::comment_start` -/
theorem comment_start_spec (s : Slice U8) (e i : Usize) (he : e.val ≤ s.val.length)
    (hi : i.val ≤ e.val) (hs : s.val.length ≤ 2 ^ 30) :
    operators.comment_start_loop s e i
      ⦃ r => r.val = i.val + firstComment (slice s.val i.val e.val) ⦄ := by
  unfold operators.comment_start_loop
  step as ⟨i1, hi1⟩
  split
  · next hlt =>
    reads []
    have hlt : i.val + 1 < e.val := by scalar_tac
    have hrec : ¬ isComment (byteAt s.val i.val) (byteAt s.val i1.val) →
        operators.comment_start_loop s e i1
          ⦃ r => r.val = i.val + firstComment (slice s.val i.val e.val) ⦄ := by
      intro hc
      apply WP.spec_mono (comment_start_spec s e i1 he (by scalar_tac) hs)
      intro r hr
      rw [slice_cons (by omega) he, slice_cons hlt he, firstComment_cons, ← hi1, ite_eq_right hc,
        ← slice_cons (by omega) he, hr, hi1]
      omega
    have hret : isComment (byteAt s.val i.val) (byteAt s.val i1.val) →
        (ok i : Result Usize) ⦃ r => r.val = i.val + firstComment (slice s.val i.val e.val) ⦄ := by
      intro hc
      rw [WP.spec_ok, slice_cons (by omega) he, slice_cons hlt he, firstComment_cons, ← hi1,
        ite_eq_left hc]; rfl
    split
    · next h1 =>
      split
      · next h2 => exact hret (.inl ⟨h1, h2⟩)
      · next h2 =>
        split
        · next h3 => rw [h1] at h3; exact absurd h3 (by decide)
        · next h3 => exact hrec (by rintro (h | h); exacts [h2 h.2, h3 h.1])
    · next h1 =>
      split
      · next h2 =>
        split
        · next h3 => exact hret (.inr ⟨h2, h3⟩)
        · next h3 => exact hrec (by rintro (h | h); exacts [h1 h.1, h3 h.2])
      · next h2 => exact hrec (by rintro (h | h); exacts [h1 h.1, h2 h.1])
  · next hlt =>
    have hl := slice_length (i := i.val) he
    rw [WP.spec_ok, firstComment_short (by rw [hl]; scalar_tac), hl]; omega
termination_by e.val - i.val
decreasing_by scalar_decr_tac

byte_match nonSql_match : operators.has_non_sql_char_loop.match_1 10 = isNonSqlOp
byte_match plusMinus_match : operators.operator_cut_loop.match_1 2 = isPlusMinus

/-- `operators::has_non_sql_char` -/
theorem has_non_sql_char_spec (s : Slice U8) (e i : Usize) (he : e.val ≤ s.val.length)
    (hs : s.val.length ≤ 2 ^ 30) :
    operators.has_non_sql_char_loop s e i
      ⦃ r => r = (slice s.val i.val e.val).any isNonSqlOp ⦄ := by
  unfold operators.has_non_sql_char_loop
  split
  · next hlt =>
    have hlt : i.val < e.val := by scalar_tac
    reads [nonSql_match]
    rw [slice_cons hlt he, List.any_cons]
    split
    · next h => rw [WP.spec_ok, h]; rfl
    · next h =>
      step as ⟨i1, hi1⟩
      apply WP.spec_mono (has_non_sql_char_spec s e i1 he hs)
      intro r hr
      rw [hr, hi1]; simp [h]
  · next hlt =>
    rw [WP.spec_ok, slice_nil (by scalar_tac)]; rfl
termination_by e.val - i.val
decreasing_by scalar_decr_tac

/-- The loop of `operators::operator_cut`: `cut` bytes of the operator are left,
and the last one was cut before. -/
theorem operator_cut_loop_spec (s : Slice U8) (start e cut : Usize) (he : e.val ≤ s.val.length)
    (h1 : start.val < cut.val) (h2 : cut.val ≤ e.val) (hs : s.val.length ≤ 2 ^ 30) :
    operators.operator_cut_loop s start cut
      ⦃ r => r.val = start.val +
        trimPlusMinus (slice s.val start.val e.val) (cut.val - start.val + 1) ⦄ := by
  unfold operators.operator_cut_loop
  step as ⟨i, hi⟩
  split
  · next hlt =>
    have hlt : start.val + 1 < cut.val := by scalar_tac
    step as ⟨i1, hi1⟩
    reads [plusMinus_match]
    have hg : (slice s.val start.val e.val)[cut.val - start.val - 1]? =
        some (byteAt s.val i1.val) := by
      rw [slice_getElem? (by omega) he]; congr 2; omega
    split
    · next hb =>
      apply WP.spec_mono (operator_cut_loop_spec s start e i1 he (by omega) (by omega) hs)
      intro r hr
      rw [hr, show cut.val - start.val + 1 = (i1.val - start.val + 1) + 1 by omega]
      conv_rhs => rw [trimPlusMinus]
      rw [ite_eq_left ⟨by omega, by
        rw [show i1.val - start.val + 1 - 1 = cut.val - start.val - 1 by omega, hg]
        simpa using hb⟩]
    · next hb =>
      rw [WP.spec_ok, trimPlusMinus, ite_eq_right (by rw [hg]; simp [hb])]; omega
  · next hlt =>
    rw [WP.spec_ok, trimPlusMinus, ite_eq_right (by scalar_tac)]; omega
termination_by cut.val
decreasing_by scalar_decr_tac

/-- `operators::operator_cut` -/
theorem operator_cut_spec (s : Slice U8) (start e : Usize) (he : e.val ≤ s.val.length)
    (h1 : start.val < e.val) (hs : s.val.length ≤ 2 ^ 30) :
    operators.operator_cut s start e
      ⦃ r => r.val = start.val + operatorLen (slice s.val start.val e.val) ⦄ := by
  unfold operators.operator_cut
  step with comment_start_spec s e start he (by omega) hs as ⟨cut, hcut⟩
  step as ⟨i, hi⟩
  have hl : operatorLen (slice s.val start.val e.val) =
      let nchars := firstComment (slice s.val start.val e.val)
      if 1 < nchars ∧ ((slice s.val start.val e.val)[nchars - 1]?.any isPlusMinus) ∧
          !(((slice s.val start.val e.val).take (nchars - 1)).any isNonSqlOp) then
        trimPlusMinus (slice s.val start.val e.val) nchars
      else nchars := rfl
  have hle : firstComment (slice s.val start.val e.val) ≤ e.val - start.val := by
    rw [← slice_length (i := start.val) he]; exact firstComment_le _
  rw [hl]; simp only
  split
  · next hlt =>
    have hlt : 1 < firstComment (slice s.val start.val e.val) := by scalar_tac
    step as ⟨i1, hi1⟩
    reads [plusMinus_match]
    have hg : (slice s.val start.val e.val)[firstComment (slice s.val start.val e.val) - 1]? =
        some (byteAt s.val i1.val) := by
      rw [slice_getElem? (by omega) he]; congr 2; omega
    rw [hg, slice_take (by omega),
      show start.val + (firstComment (slice s.val start.val e.val) - 1) = i1.val by omega]
    split
    · next hb =>
      step with has_non_sql_char_spec s i1 start (by omega) hs as ⟨b1, hb1⟩
      split
      · next h =>
        rw [WP.spec_ok, ite_eq_right (by rw [← hb1, h]; simp)]; exact hcut
      · next h =>
        rw [ite_eq_left ⟨hlt, by simpa using hb, by rw [← hb1]; simpa using h⟩]
        apply WP.spec_mono (operator_cut_loop_spec s start e i1 he (by omega) (by omega) hs)
        intro r hr
        rw [hr]; congr 2; omega
    · next hb =>
      rw [WP.spec_ok, ite_eq_right (by simp [hb])]; exact hcut
  · next hlt =>
    rw [WP.spec_ok, ite_eq_right (by scalar_tac)]; exact hcut

theorem tok_eqs :
    pg_grammar_tables.pg18.tok.EQUALS_GREATER = 271#u16 ∧
    pg_grammar_tables.pg18.tok.LESS_EQUALS = 272#u16 ∧
    pg_grammar_tables.pg18.tok.GREATER_EQUALS = 273#u16 ∧
    pg_grammar_tables.pg18.tok.NOT_EQUALS = 274#u16 ∧
    pg_grammar_tables.pg18.tok.Op = 265#u16 := by
  unfold pg_grammar_tables.pg18.tok.EQUALS_GREATER pg_grammar_tables.pg18.tok.LESS_EQUALS
    pg_grammar_tables.pg18.tok.GREATER_EQUALS pg_grammar_tables.pg18.tok.NOT_EQUALS
    pg_grammar_tables.pg18.tok.Op
  exact ⟨rfl, rfl, rfl, rfl, rfl⟩

theorem fixed_operator_eq (a b : U8) :
    operators.fixed_operator a b = ok ((fixedOf [a, b]).map (·.2.2)) := by
  unfold operators.fixed_operator
  obtain ⟨h1, h2, h3, h4, -⟩ := tok_eqs
  simp only [h1, h2, h3, h4]
  split
  · split
    · rfl
    · next h =>
      have h : ¬ b = 62#u8 := h
      simp +decide only [fixedOf, h, and_false, false_and, ite_false, Option.map_none]
  · split
    · rfl
    · rfl
    · next h h' =>
      have h : ¬ b = 61#u8 := h
      have h' : ¬ b = 62#u8 := h'
      simp +decide only [fixedOf, h, h', and_false, ite_false, Option.map_none]
  · split
    · rfl
    · next h =>
      have h : ¬ b = 61#u8 := h
      simp +decide only [fixedOf, h, and_false, false_and, ite_false, Option.map_none]
  · split
    · rfl
    · next h =>
      have h : ¬ b = 61#u8 := h
      simp +decide only [fixedOf, h, and_false, false_and, ite_false, Option.map_none]
  · next g1 g2 g3 g4 =>
    have g1 : ¬ a = 61#u8 := g1
    have g2 : ¬ a = 60#u8 := g2
    have g3 : ¬ a = 62#u8 := g3
    have g4 : ¬ a = 33#u8 := g4
    simp only [fixedOf, g1, g2, g3, g4, false_and, ite_false, Option.map_none]

theorem char_code (b : U8) :
    core.convert.num.FromU16U8.from b = (⟨BitVec.ofNat 16 b.val⟩ : U16) := by
  revert b; each_byte

/-- `operators::fixed_or_self` -/
theorem fixed_or_self_spec (s : Slice U8) (start e : Usize) (he : e.val ≤ s.val.length)
    (h1 : start.val < e.val) (_hs : s.val.length ≤ 2 ^ 30) :
    operators.fixed_or_self s start e
      ⦃ r => r = (fixedOf (slice s.val start.val e.val)).map (·.2.2) ⦄ := by
  unfold operators.fixed_or_self
  reads []
  step as ⟨i, hi⟩
  split
  · next heq =>
    have heq : e.val = start.val + 1 := by rw [heq, hi]
    reads [Classes.is_self_eq, char_code]
    rw [slice_cons h1 he, slice_nil (by omega), fixedOf]
    split <;> simp
  · next hne =>
    have hne : e.val ≠ start.val + 1 := fun h => hne (UScalar.eq_of_val_eq (by rw [h, hi]))
    step as ⟨i1, hi1⟩
    split
    · next heq =>
      have heq : e.val = start.val + 2 := by rw [heq, hi1]
      rw [fixed_operator_eq, WP.spec_ok, slice_cons h1 he, slice_cons (by omega) he,
        slice_nil (by omega), hi]
    · next hne1 =>
      have hne1 : e.val ≠ start.val + 2 := fun h => hne1 (UScalar.eq_of_val_eq (by rw [h, hi1]))
      rw [WP.spec_ok, slice_cons h1 he, slice_cons (by omega) he, slice_cons (by omega) he]
      rfl

/-! ### The machine at an operator -/

theorem isSelf_eq (b : U8) : isSelf b = self.has b := by revert b; each_byte

/-- What `{operator}`'s action returns, in the Rust code's order. -/
theorem operatorAction_eq (c : Ctx) (st : St) (start : Nat) (yytext : List U8) :
    operatorAction c st start yytext =
      let nchars := operatorLen yytext
      let st := { st with yylloc := start, pos := start + nchars }
      match if nchars < yytext.length then fixedOf (yytext.take nchars) else none with
      | some (_, _, code) => st.ret code .none
      | none =>
        if 64 ≤ nchars then yyerror c st 988 (toStr "operator too long")
        else st.ret 265#u16 (.str (yytext.take nchars)) := by
  unfold operatorAction
  simp only [namedatalen]
  split
  · next hlt =>
    match ht : yytext.take (operatorLen yytext) with
    | [] => rfl
    | [a] =>
      have : yytext.getD 0 0#u8 = a := by
        match yytext, ht with
        | b :: w, ht =>
          match hn : operatorLen (b :: w), ht with
          | n + 1, ht => simp at ht; simp [ht.1]
      simp only [List.map_cons, List.map_nil, this, isSelf_eq, fixedOf]
      split <;> rfl
    | [a, b] =>
      have hv : ∀ {x : U8} (y : U8), x.val = y.val → x = y := fun _ h => UScalar.eq_of_val_eq h
      simp only [List.map_cons, List.map_nil, fixedOf]
      split
      · next h => simp at h
      · next h =>
        simp only [List.cons.injEq, and_true] at h
        obtain rfl := hv 61#u8 h.1; obtain rfl := hv 62#u8 h.2; rfl
      · next h =>
        simp only [List.cons.injEq, and_true] at h
        obtain rfl := hv 62#u8 h.1; obtain rfl := hv 61#u8 h.2; rfl
      · next h =>
        simp only [List.cons.injEq, and_true] at h
        obtain rfl := hv 60#u8 h.1; obtain rfl := hv 61#u8 h.2; rfl
      · next h =>
        simp only [List.cons.injEq, and_true] at h
        obtain rfl := hv 60#u8 h.1; obtain rfl := hv 62#u8 h.2; rfl
      · next h =>
        simp only [List.cons.injEq, and_true] at h
        obtain rfl := hv 33#u8 h.1; obtain rfl := hv 61#u8 h.2; rfl
      · next h0 h1 h2 h3 h4 h5 =>
        have n1 : ¬ (a = 61#u8 ∧ b = 62#u8) := by rintro ⟨rfl, rfl⟩; exact h1 rfl
        have n2 : ¬ (a = 60#u8 ∧ b = 61#u8) := by rintro ⟨rfl, rfl⟩; exact h3 rfl
        have n3 : ¬ (a = 62#u8 ∧ b = 61#u8) := by rintro ⟨rfl, rfl⟩; exact h2 rfl
        have n4 : ¬ (a = 60#u8 ∧ b = 62#u8) := by rintro ⟨rfl, rfl⟩; exact h4 rfl
        have n5 : ¬ (a = 33#u8 ∧ b = 61#u8) := by rintro ⟨rfl, rfl⟩; exact h5 rfl
        simp only [n1, n2, n3, n4, n5, ite_false]; rfl
    | a :: b :: d :: w =>
      simp only [List.map_cons]
      split
      all_goals first | rfl | next h => simp at h
  · rfl

theorem operatorLen_bounds {w : List U8} (h : 0 < firstComment w) :
    0 < operatorLen w ∧ operatorLen w ≤ w.length := by
  have hle := firstComment_le w
  have ht : ∀ n, 0 < n → 0 < trimPlusMinus w n + (if n = 1 then 1 else 0) ∧
      trimPlusMinus w n ≤ n := by
    intro n
    induction n with
    | zero => omega
    | succ n ih =>
      intro _
      rw [trimPlusMinus]
      split
      · next h => have := ih (by omega); split_ifs at this ⊢ <;> omega
      · split_ifs <;> omega
  have hl : operatorLen w = if 1 < firstComment w ∧ (w[firstComment w - 1]?.any isPlusMinus) ∧
      !((w.take (firstComment w - 1)).any isNonSqlOp) then trimPlusMinus w (firstComment w)
      else firstComment w := rfl
  rw [hl]
  split
  · next h1 => have := ht (firstComment w) h; split_ifs at this <;> omega
  · omega

theorem firstComment_pos {i e : Nat} (hc : NoBlank src i) (h : i < e) (he : e ≤ src.length) :
    0 < firstComment (slice src i e) := by
  rw [slice_cons h he]
  by_cases h1 : i + 1 < e
  · rw [slice_cons h1 he, firstComment_cons, ite_eq_right]
    · exact Nat.succ_pos _
    · rintro (h | h)
      · exact hc.comment h
      · exact hc.line h
  · rw [slice_nil (by omega), firstComment_short (by simp)]; simp

theorem fixedOf_rule {w : List U8} {k : Nat} {p : Pat} {code : U16}
    (h : fixedOf w = some (k, p, code)) :
    Start.initial.pats[k]? = some p ∧ operatorRule w = k ∧
      ∀ (c : Ctx) (st : St) (start : Nat),
        initialAction c st start p w = some ((st.set_yylloc start).ret code .none) := by
  refine ⟨?_, by rw [operatorRule, h]; rfl, ?_⟩
  · match w, h with
    | [a], h => simp only [fixedOf] at h; split_ifs at h; cases h; rfl
    | [a, b], h => simp only [fixedOf] at h; split_ifs at h <;> (cases h; rfl)
  · intro c st start
    match w, h with
    | [a], h => simp only [fixedOf] at h; split_ifs at h; cases h; rfl
    | [a, b], h => simp only [fixedOf] at h; split_ifs at h <;> (cases h; rfl)

/-- What the machine answers at an operator. -/
def operatorOutcome (src : List U8) (i : Nat) : Outcome :=
  let e := i + span op_chars.has (src.drop i)
  let w := slice src i e
  match fixedOf w with
  | some (_, _, code) => ⟨.Ok ⟨code, .none, i, e⟩, []⟩
  | none =>
    let n := operatorLen w
    match if n < w.length then fixedOf (w.take n) else none with
    | some (_, _, code) => ⟨.Ok ⟨code, .none, i, i + n⟩, []⟩
    | none =>
      if 64 ≤ n then ⟨.Err (Diag.yyerror 111#u16 src (toStr "operator too long") i (i + n)), []⟩
      else ⟨.Ok ⟨265#u16, .str (w.take n), i, i + n⟩, []⟩

theorem answers_operator {c : Ctx} {i : Nat} (h0 : op_chars.has (byteAt c.src i) = true)
    (hc : NoBlank c.src i) : Answers c i (operatorOutcome c.src i) := by
  rintro st ⟨h1, h2, h3⟩
  subst h2
  have hch := choice_operator h0 hc
  have hlt := lt_of_byteAt_ne (op_ne_zero h0)
  have hpos : 0 < span op_chars.has (c.src.drop st.pos) := by rw [span_drop hlt, h0]; simp
  have hw : (c.src.drop st.pos).take (span op_chars.has (c.src.drop st.pos)) =
      slice c.src st.pos (st.pos + span op_chars.has (c.src.drop st.pos)) := by
    unfold slice; congr 1; omega
  simp only [hw] at hch
  unfold operatorOutcome
  simp only
  split
  · next k p code hf =>
    obtain ⟨r1, r2, r3⟩ := fixedOf_rule hf
    rw [r2] at hch
    have ht := turn_initial h1 hch hpos r1
    rw [hw, r3] at ht
    rw [run_stop ht]; simp [St.set_yylloc, h3]
  · next hf =>
    rw [operatorRule, hf] at hch
    have ht := turn_initial (p := .operator) h1 hch hpos rfl
    rw [hw, initialAction, operatorAction_eq] at ht
    simp only at ht
    split
    · next k p code hf2 =>
      rw [hf2] at ht; rw [run_stop ht]; simp [h3]
    · next hf2 =>
      rw [hf2] at ht; simp only at ht
      split
      · next h64 => rw [ite_eq_left h64] at ht; rw [run_stop ht]; simp [siteAt, h3]
      · next h64 => rw [ite_eq_right h64] at ht; rw [run_stop ht]; simp [h3]

/-! ### The Rust functions -/

/-- `operators::operator_end` -/
theorem operator_end_loop_spec (s : Slice U8) (e : Usize) (hs : s.val.length ≤ 2 ^ 30) :
    operators.operator_end_loop s e
      ⦃ r => r.val = e.val + span op_chars.has (s.val.drop e.val) ⦄ := by
  unfold operators.operator_end_loop
  reads [Classes.is_op_char_eq]
  split
  · next hb =>
    have hlt := lt_of_byteAt_ne (op_ne_zero hb)
    step as ⟨e1, he1⟩
    apply WP.spec_mono (operator_end_loop_spec s e1 hs)
    intro r hr
    rw [hr, he1, span_drop hlt, hb]; simp only [ite_true]; omega
  · next hb =>
    rw [WP.spec_ok, span_drop_eq_zero (fun _ => by simpa using hb)]; rfl
termination_by s.val.length - e.val
decreasing_by scalar_decr_tac

/-- `Lexer::lex_operator` -/
theorem lex_operator_spec (self : lexer.Lexer) (start : Usize) (sink : token.Sink)
    (hi : Input (text self)) (h0 : op_chars.has (byteAt (text self) start.val) = true)
    (hc : NoBlank (text self) start.val) :
    operators.Lexer.lex_operator self start
      ⦃ (r, self') => Lexes self start.val sink r self' sink ⦄ := by
  unfold text at *
  have hlen := hi.len
  have hans : Answers (ctx self) start.val (operatorOutcome (strBytes self.src).val start.val) :=
    answers_operator h0 hc
  have hlt := lt_of_byteAt_ne (op_ne_zero h0)
  have hle := add_span_le op_chars.has (l := (strBytes self.src).val) (i := start.val) (by omega)
  have hpos : 0 < span op_chars.has ((strBytes self.src).val.drop start.val) := by
    rw [span_drop hlt, h0]; simp
  unfold operators.Lexer.lex_operator operators.operator_end
  obtain ⟨-, -, -, -, hOp⟩ := tok_eqs
  simp only [bytes_eq, bind_ok, Std.bind_assoc]
  step as ⟨e0, he0⟩
  step with operator_end_loop_spec as ⟨e, he⟩
  have he : e.val = start.val + span op_chars.has ((strBytes self.src).val.drop start.val) := by
    rw [span_drop hlt, h0, he, he0]; simp only [ite_true]; omega
  step with fixed_or_self_spec (strBytes self.src) start e (by omega) (by omega) (by omega)
    as ⟨o, ho⟩
  unfold operatorOutcome at hans
  simp only [← he] at hans
  have hw : (slice (strBytes self.src).val start.val e.val).length = e.val - start.val :=
    slice_length (by omega)
  cases hf : fixedOf (slice (strBytes self.src).val start.val e.val) with
  | some q =>
    obtain ⟨k, p, code⟩ := q
    rw [hf] at ho hans
    subst ho
    exact Lexes.tok_spec hans (by omega) (by omega) (by omega) trivial
  | none =>
    rw [hf] at ho hans
    subst ho
    simp only [Option.map_none] at hans ⊢
    step with operator_cut_spec (strBytes self.src) start e (by omega) (by omega) (by omega)
      as ⟨cut, hcut⟩
    have hb := operatorLen_bounds (w := slice (strBytes self.src).val start.val e.val)
      (firstComment_pos hc (by omega) (by omega))
    rw [hw] at hb hans
    -- What the action returns when no fixed token is left
    have hrest : (if operatorLen (slice (strBytes self.src).val start.val e.val) < e.val - start.val
          then fixedOf ((slice (strBytes self.src).val start.val e.val).take
            (operatorLen (slice (strBytes self.src).val start.val e.val))) else none) = none →
        (do
          let i ← cut - start
          if i >= NAMEDATALEN then
            let s1 ← site.table.scan_l.L988
            let pe ← lexer.Lexer.yyerror self s1 (toStr "operator too long") start cut
            ok (core.result.Result.Err pe, self)
          else
            let i1 ← lift (UScalar.cast .U32 start)
            let i2 ← lift (UScalar.cast .U32 i)
            let (t, self1) ← lexer.Lexer.token self pg_grammar_tables.pg18.tok.Op start cut
              (token.TokenValue.Str (token.StrSpan.Source i1 i2))
            ok (core.result.Result.Ok t, self1) : Result _)
          ⦃ (r, self') => Lexes self start.val sink r self' sink ⦄ := by
      intro hnone
      rw [hnone] at hans
      simp only [← hcut] at hans
      step as ⟨i, hi1⟩
      have hnd : NAMEDATALEN.val = 64 := by unfold NAMEDATALEN; rfl
      split
      · next h64 =>
        rw [ite_eq_left (by scalar_tac)] at hans
        simp only [L988_eq, bind_ok, Lexer.yyerror_eq self _ _ start cut (by omega) (by omega),
          WP.spec_ok]
        exact Lexes.err hans
      · next h64 =>
        rw [ite_eq_right (by scalar_tac)] at hans
        obtain ⟨v1, v2⟩ := valOf_source (src := (strBytes self.src).val) (buf := sink.buf.val) (start := start)
          (e := cut) (l := i) (by omega) (by omega) (by omega) (by omega)
        simp only [hOp, lift_eq, bind_ok]
        rw [slice_take (by omega), ← hcut, slice, ← v1] at hans
        exact Lexes.tok_spec hans (by omega) (by omega) (by omega) v2
    split
    · next hcute =>
      have hcute : operatorLen (slice (strBytes self.src).val start.val e.val) < e.val - start.val := by
        scalar_tac
      step with fixed_or_self_spec (strBytes self.src) start cut (by omega) (by omega) (by omega)
        as ⟨o1, ho1⟩
      rw [ite_eq_left hcute] at hans hrest
      rw [slice_take (by omega), ← hcut] at hans hrest
      cases hf2 : fixedOf (slice (strBytes self.src).val start.val cut.val) with
      | some q =>
        obtain ⟨k, p, code⟩ := q
        rw [hf2] at ho1 hans
        subst ho1
        simp only at hans
        exact Lexes.tok_spec hans (by omega) (by omega) (by omega) trivial
      | none =>
        rw [hf2] at ho1
        subst ho1
        exact hrest hf2
    · next hcute =>
      exact hrest (by rw [ite_eq_right]; scalar_tac)

end ScanL
