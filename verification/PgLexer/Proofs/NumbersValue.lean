/-
Numbers, their values: `numbers::integer_value` is `strtoint32` on every token
that the scanner passes to it.
-/
import PgLexer.Proofs.NumbersScan
import PgLexer.Proofs.Token
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL.Numbers

/-! ### A digit -/

/-- `b` is a digit of `base`. -/
def isDigit (base : Nat) (b : U8) : Bool := hexdigit.has b && decide (digitVal b < base)

/-- What `numbers::digit_value` answers. -/
def DigitValue (b : U8) (base : U32) : Option U32 → Prop
  | some d => isDigit base.val b = true ∧ d.val = digitVal b
  | none => isDigit base.val b = false

theorem hexdigit_iff : ∀ b : U8, hexdigit.has b = decide
    (48 ≤ b.val ∧ b.val ≤ 57 ∨ 97 ≤ b.val ∧ b.val ≤ 102 ∨ 65 ≤ b.val ∧ b.val ≤ 70) := by
  each_byte

theorem from_u8 : ∀ i : U8, (core.convert.num.FromU32U8.from i).val = i.val := by each_byte

theorem DigitValue.small {b : U8} {base v : U32} (h : hexdigit.has b = true)
    (hv : v.val = digitVal b) :
    (if v < base then ok (some v) else ok none : Result (Option U32)) ⦃ r => DigitValue b base r ⦄ := by
  split
  · next hlt => rw [WP.spec_ok]; exact ⟨by simp only [isDigit, h]; scalar_tac, hv⟩
  · next hlt => rw [WP.spec_ok]; simp only [DigitValue, isDigit, h]; scalar_tac

theorem DigitValue.letter {b i : U8} {base : U32} (h : hexdigit.has b = true)
    (hv : i.val + 10 = digitVal b) :
    (do
      let value ← core.convert.num.FromU32U8.from i + 10#u32
      if value < base then ok (some value) else ok none : Result (Option U32))
      ⦃ r => DigitValue b base r ⦄ := by
  have := from_u8 i
  step as ⟨v, h2⟩
  exact DigitValue.small h (by omega)

/-- `numbers::digit_value` -/
theorem digit_value_spec (b : U8) (base : U32) :
    numbers.digit_value b base ⦃ r => DigitValue b base r ⦄ := by
  have hd : digitVal b = if 48 ≤ b.val ∧ b.val ≤ 57 then b.val - 48
      else if 97 ≤ b.val ∧ b.val ≤ 102 then b.val - 87
      else if 65 ≤ b.val ∧ b.val ≤ 70 then b.val - 55 else 0 := rfl
  have hh := hexdigit_iff b
  have no : hexdigit.has b = false → (ok none : Result (Option U32)) ⦃ r => DigitValue b base r ⦄ := by
    intro h; rw [WP.spec_ok]; simp [DigitValue, isDigit, h]
  unfold numbers.digit_value
  simp only [lift_eq, bind_ok]
  repeat' split
  all_goals
    first
    | exact no (by rw [hh, decide_eq_false_iff_not]; scalar_tac)
    | step as ⟨i, hi⟩
      all_goals
        first
        | scalar_tac
        | exact DigitValue.small (by rw [hh, decide_eq_true_eq]; scalar_tac)
            (by rw [from_u8, hd]; split_ifs <;> scalar_tac)
        | exact DigitValue.letter (by rw [hh, decide_eq_true_eq]; scalar_tac)
            (by rw [hd]; split_ifs <;> scalar_tac)

/-! ### A number -/

/-- The value of the digits `w`, read after `v`. -/
def accum (base v : Nat) (w : List U8) : Nat :=
  (w.filter fun c => c.val ≠ 95).foldl (fun v c => v * base + digitVal c) v

theorem accum_digit {base v : Nat} {c : U8} {w : List U8} (h : c ≠ 95#u8) :
    accum base v (c :: w) = accum base (v * base + digitVal c) w := by
  have : c.val ≠ 95 := fun e => h (val_eq.1 e)
  simp [accum, this]

theorem accum_under {base v : Nat} {w : List U8} :
    accum base v (95#u8 :: w) = accum base v w := by simp [accum]

theorem le_accum {base v : Nat} (hb : 0 < base) (w : List U8) : v ≤ accum base v w := by
  unfold accum
  induction w.filter fun c => c.val ≠ 95 generalizing v with
  | nil => exact Nat.le_refl _
  | cons c w ih =>
    refine Nat.le_trans ?_ (ih (v := v * base + digitVal c))
    exact Nat.le_trans (Nat.le_mul_of_pos_right v hb) (Nat.le_add_right _ _)

/-- `limit` is `-(PG_INT32_MIN / base)`: past it the next digit overflows, and up
to it the next digit fits in a `u32`. -/
structure Limit (base limit : U32) : Prop where
  pos : 2 ≤ base.val
  over : 2 ^ 31 ≤ (limit.val + 1) * base.val
  fits : limit.val * base.val + base.val ≤ 2 ^ 32

theorem isDigit_zero (base : Nat) : isDigit base 0#u8 = false := by
  simp [isDigit, show hexdigit.has 0#u8 = false by decide]

theorem isDigit_under (base : Nat) : isDigit base 95#u8 = false := by
  simp [isDigit, show hexdigit.has 95#u8 = false by decide]

/-- What `numbers::accumulate` answers: the value of the digits, and where they
end; nothing only for a value past `i32`. -/
def Accumulated (text : List U8) (v : Nat) : Option (U32 × Usize) → Prop
  | some (tmp, e) => tmp.val = v ∧ e.val = text.length
  | none => 2 ^ 31 ≤ v

/-- `numbers::accumulate`, when all that is left are digits and the `_` between
them. -/
theorem accumulate_loop_spec (s : Slice U8) (firstdigit : Usize) (base limit tmp : U32) (ptr : Usize)
    (hl : Limit base limit) (hle : ptr.val ≤ s.val.length)
    (hrest : sepEnd (isDigit base.val) s.val ptr.val = s.val.length)
    (hfirst : base = 10#u32 → ptr = firstdigit → byteAt s.val ptr.val ≠ 95#u8)
    (hptr : firstdigit.val ≤ ptr.val) :
    numbers.accumulate_loop s firstdigit base limit tmp ptr
      ⦃ r => Accumulated s.val (accum base.val tmp.val (s.val.drop ptr.val)) r ⦄ := by
  unfold numbers.accumulate_loop
  reads []
  step with digit_value_spec as ⟨o, ho⟩
  have hlt : ∀ c, byteAt s.val ptr.val = c → c ≠ 0#u8 → ptr.val < s.val.length := by
    intro c h h0; exact lt_of_byteAt_ne (by rw [h]; exact h0)
  have he := sepEnd_eq (src := s.val) (isDigit_zero base.val) ptr.val
  cases o with
  | some d =>
    obtain ⟨h1, h2⟩ := ho
    have hne : byteAt s.val ptr.val ≠ 0#u8 := by
      intro e; rw [e, isDigit_zero] at h1; cases h1
    have hn95 : byteAt s.val ptr.val ≠ 95#u8 := by
      intro e; rw [e, isDigit_under] at h1; cases h1
    have hlt := lt_of_byteAt_ne hne
    rw [ite_eq_left h1, hrest] at he
    rw [drop_eq_cons hlt, accum_digit hn95]
    have hd : digitVal (byteAt s.val ptr.val) < base.val := by
      simp only [isDigit, Bool.and_eq_true, decide_eq_true_eq] at h1; exact h1.2
    obtain ⟨l1, l2, l3⟩ := hl
    simp only
    split
    · next hgt =>
      rw [WP.spec_ok]
      have hgt : limit.val + 1 ≤ tmp.val := by scalar_tac
      refine Nat.le_trans ?_ (le_accum (by omega) _)
      exact Nat.le_trans l2 (Nat.le_trans (Nat.mul_le_mul_right _ hgt) (Nat.le_add_right _ _))
    · next hgt =>
      have hgt : tmp.val ≤ limit.val := by scalar_tac
      have hm := Nat.mul_le_mul_right base.val hgt
      have hs : UScalar.size .U32 = 2 ^ 32 := by scalar_tac
      step as ⟨ptr1, hp1⟩
      have ht : (core.num.U32.wrapping_add (core.num.U32.wrapping_mul tmp base) d).val =
          tmp.val * base.val + digitVal (byteAt s.val ptr.val) := by
        rw [core.num.U32.wrapping_add_val_eq, core.num.U32.wrapping_mul_val_eq, hs,
          Nat.mod_eq_of_lt (a := tmp.val * base.val) (by omega), h2, Nat.mod_eq_of_lt (by omega)]
      apply WP.spec_mono (accumulate_loop_spec s firstdigit base limit _ ptr1 ⟨l1, l2, l3⟩
        (by omega) (by rw [hp1]; exact he.symm) (by intro _ e; rw [← e] at hptr; omega) (by omega))
      intro r hr
      rw [ht, hp1] at hr; exact hr
  | none =>
    have h1 : isDigit base.val (byteAt s.val ptr.val) = false := ho
    rw [ite_eq_right (by simp [h1]), hrest] at he
    simp only
    split
    · next h95 =>
      have h95 : byteAt s.val ptr.val = 95#u8 := h95
      have hlt := lt_of_byteAt_ne (l := s.val) (i := ptr.val) (by rw [h95]; decide)
      by_cases hd : isDigit base.val (byteAt s.val (ptr.val + 1)) = true
      · rw [ite_eq_left ⟨h95, hd⟩] at he
        have hlt1 : ptr.val + 1 < s.val.length := lt_of_byteAt_ne (by
          intro e; rw [e, isDigit_zero] at hd; cases hd)
        -- After the `_`
        have go : (do
            let ptr1 ← ptr + 1#usize
            let o1 ← numbers.digit_value (byteAt s.val ptr1.val) base
            let cf ← core.option.Option.Insts.CoreOpsTry_traitTry.branch o1
            match cf with
            | core.ops.control_flow.ControlFlow.Continue _ =>
              numbers.accumulate_loop s firstdigit base limit tmp ptr1
            | core.ops.control_flow.ControlFlow.Break residual =>
              core.option.Option.Insts.CoreOpsTry_traitFromResidualOptionNever.from_residual
                (Std.U32 × Std.Usize) residual : Result _)
            ⦃ r => Accumulated s.val (accum base.val tmp.val (s.val.drop ptr.val)) r ⦄ := by
          step as ⟨ptr1, hp1⟩
          step with digit_value_spec as ⟨o1, ho1⟩
          rw [hp1] at ho1
          cases o1 with
          | none => rw [show isDigit base.val (byteAt s.val (ptr.val + 1)) = false from ho1] at hd; cases hd
          | some d1 =>
            simp only [branch_some, bind_ok]
            apply WP.spec_mono (accumulate_loop_spec s firstdigit base limit tmp ptr1 hl
              (by omega) (by
                rw [hp1, sepEnd_eq (isDigit_zero base.val), ite_eq_left hd]; exact he.symm)
              (by intro _ e; rw [← e] at hptr; omega) (by omega))
            intro r hr
            rw [drop_eq_cons hlt, h95, accum_under, ← hp1]; exact hr
        split
        · next h10 =>
          split
          · next hf => exact absurd h95 (hfirst h10 hf)
          · exact go
        · exact go
      · rw [ite_eq_right (by simp [hd])] at he; omega
    · next h95 =>
      have h95 : ¬ byteAt s.val ptr.val = 95#u8 := h95
      rw [ite_eq_right (by simp [h95])] at he
      rw [WP.spec_ok, List.drop_eq_nil_of_le (Nat.le_of_eq he)]
      exact ⟨rfl, he.symm⟩
termination_by s.val.length - ptr.val
decreasing_by all_goals scalar_decr_tac

/-! ### The value of a token -/

/-- The value of a number, if it is not past `i32`. -/
def valueOf (base : Nat) (digits : List U8) : Option Int :=
  if accum base 0 digits < 2 ^ 31 then some (accum base 0 digits : Int) else none

def Radix.base : Radix → Nat
  | .hex => 16
  | .oct => 8
  | .bin => 2

theorem strtoint32_radix {x : U8} {rest : List U8} {r : Radix} (h : radixOf x = some r) :
    strtoint32 (48#u8 :: x :: rest) = valueOf r.base rest := by
  unfold radixOf at h
  split at h
  · next hc => cases h; rcases hc with rfl | rfl <;> rfl
  · split at h
    · next hc => cases h; rcases hc with rfl | rfl <;> rfl
    · split at h
      · next hc => cases h; rcases hc with rfl | rfl <;> rfl
      · cases h

theorem strtoint32_dec {l : List U8}
    (h : byteAt l 0 = 48#u8 → radixOf (byteAt l 1) = none) : strtoint32 l = valueOf 10 l := by
  match l with
  | [] => rfl
  | [_] => rfl
  | z :: x :: rest =>
    have h : z = 48#u8 → radixOf x = none := h
    have e : ∀ n : U8, x.val = n.val ↔ x = n := fun n => val_eq
    have hz : z.val = 48 ↔ z = 48#u8 := val_eq (b := 48#u8)
    have hr : z = 48#u8 → ¬ (x = 120#u8 ∨ x = 88#u8) ∧ ¬ (x = 111#u8 ∨ x = 79#u8) ∧
        ¬ (x = 98#u8 ∨ x = 66#u8) := by
      intro hz; have := h hz
      unfold radixOf at this
      split_ifs at this with h1 h2 h3
      exact ⟨h1, h2, h3⟩
    have h1 := e 120#u8; have h2 := e 88#u8; have h3 := e 111#u8
    have h4 := e 79#u8; have h5 := e 98#u8; have h6 := e 66#u8
    have n1 : ¬ (z.val = 48 ∧ (x.val = 120 ∨ x.val = 88)) := by
      rintro ⟨a, b⟩; exact (hr (hz.1 a)).1 (b.imp h1.1 h2.1)
    have n2 : ¬ (z.val = 48 ∧ (x.val = 111 ∨ x.val = 79)) := by
      rintro ⟨a, b⟩; exact (hr (hz.1 a)).2.1 (b.imp h3.1 h4.1)
    have n3 : ¬ (z.val = 48 ∧ (x.val = 98 ∨ x.val = 66)) := by
      rintro ⟨a, b⟩; exact (hr (hz.1 a)).2.2 (b.imp h5.1 h6.1)
    unfold strtoint32
    simp only [ite_eq_right n1, ite_eq_right n2, ite_eq_right n3]
    rfl

/-- A {decinteger}. -/
structure IsDecimal (t : List U8) : Prop where
  first : decdigit.has (byteAt t 0) = true
  rest : sepEnd decdigit.has t 1 = t.length

/-- A {hexinteger}, {octinteger} or {bininteger}. -/
structure IsRadix (r : Radix) (t : List U8) : Prop where
  zero : byteAt t 0 = 48#u8
  letter : radixOf (byteAt t 1) = some r
  digits : 2 < t.length
  rest : sepEnd r.digit t 2 = t.length

byte_match c_isspace_match : numbers.c_isspace.match_1 6 =
  fun b => b == 32#u8 || b == 9#u8 || b == 10#u8 || b == 13#u8 || b == 11#u8 || b == 12#u8

theorem c_isspace_digit {b : U8} (h : decdigit.has b = true) :
    numbers.c_isspace b = ok false := by
  unfold numbers.c_isspace
  rw [c_isspace_match]; congr 1
  have : ∀ b : U8, decdigit.has b = true →
      (b == 32#u8 || b == 9#u8 || b == 10#u8 || b == 13#u8 || b == 11#u8 || b == 12#u8) = false := by
    each_byte
  exact this b h

theorem c_isspace_zero : numbers.c_isspace 0#u8 = ok false := by
  unfold numbers.c_isspace; rw [c_isspace_match]; congr 1

/-- The base and its limit. -/
def baseOf : Option Radix → U32 × U32
  | some .hex => (16#u32, 134217728#u32)
  | some .oct => (8#u32, 268435456#u32)
  | some .bin => (2#u32, 1073741824#u32)
  | none => (10#u32, 214748364#u32)

theorem base_match (c : U8) :
    numbers.integer_value.match_3 (fun _ => Result (U32 × U32)) c
      (fun _ => ok (16#u32, 134217728#u32)) (fun _ => ok (16#u32, 134217728#u32))
      (fun _ => ok (8#u32, 268435456#u32)) (fun _ => ok (8#u32, 268435456#u32))
      (fun _ => ok (2#u32, 1073741824#u32)) (fun _ => ok (2#u32, 1073741824#u32))
      (fun _ => ok (10#u32, 214748364#u32)) = ok (baseOf (radixOf c)) := by
  split
  all_goals try rfl
  next h1 h2 h3 h4 h5 h6 =>
    have h1 : ¬ c = 120#u8 := h1
    have h2 : ¬ c = 88#u8 := h2
    have h3 : ¬ c = 111#u8 := h3
    have h4 : ¬ c = 79#u8 := h4
    have h5 : ¬ c = 98#u8 := h5
    have h6 : ¬ c = 66#u8 := h6
    simp only [radixOf, h1, h2, h3, h4, h5, h6, or_self, ite_false, baseOf]

theorem limit_of (r : Option Radix) : Limit (baseOf r).1 (baseOf r).2 := by
  cases r with
  | none => exact ⟨by decide, by decide, by decide⟩
  | some r => cases r <;> exact ⟨by decide, by decide, by decide⟩

theorem isDigit_dec : isDigit 10 = decdigit.has := by
  funext c; revert c; each_byte

theorem isDigit_radix (r : Radix) : isDigit r.base = r.digit := by
  funext c; cases r <;> (revert c; each_byte)

/-- `numbers::integer_value` once the base is known, for a number without a
sign. -/
theorem integer_tail_spec (s : Slice U8) (base limit : U32) (ptr : Usize) (hl : Limit base limit)
    (hlt : ptr.val < s.val.length)
    (hrest : sepEnd (isDigit base.val) s.val ptr.val = s.val.length)
    (hfirst : base = 10#u32 → byteAt s.val ptr.val ≠ 95#u8) :
    (do
      let o ← numbers.accumulate s ptr base limit
      let cf ← core.option.Option.Insts.CoreOpsTry_traitTry.branch o
      match cf with
      | core.ops.control_flow.ControlFlow.Continue val =>
        let (tmp, ptr3) := val
        if ptr3 = ptr
        then ok none
        else do
          let ptr4 ← numbers.integer_value_loop1 s ptr3
          if (byteAt s.val ptr4.val != 0#u8) = true
          then ok none
          else
            if tmp > IScalar.hcast .U32 core.num.I32.MAX
            then ok none
            else ok (some (UScalar.hcast .I32 tmp))
      | core.ops.control_flow.ControlFlow.Break residual =>
        core.option.Option.Insts.CoreOpsTry_traitFromResidualOptionNever.from_residual
          Std.I32 residual : Result (Option Std.I32))
      ⦃ r => r.map (·.val) = valueOf base.val (s.val.drop ptr.val) ⦄ := by
  step with accumulate_loop_spec s ptr base limit 0#u32 ptr hl (by omega) hrest
    (fun h _ => hfirst h) (Nat.le_refl _) as ⟨o, ho⟩
  unfold valueOf
  cases o with
  | none =>
    have ho : 2 ^ 31 ≤ accum base.val 0 (s.val.drop ptr.val) := ho
    simp only [branch_none, bind_ok, from_residual_none, WP.spec_ok]
    rw [ite_eq_right (by omega)]; rfl
  | some p =>
    obtain ⟨tmp, e⟩ := p
    obtain ⟨h1, h2⟩ := ho
    simp only [branch_some, bind_ok, uncurry_apply_pair]
    have hne : ¬ e = ptr := by rintro rfl; omega
    have h0 : byteAt s.val e.val = 0#u8 := byteAt_of_le (by omega)
    rw [ite_eq_right hne, numbers.integer_value_loop1]
    reads [h0, c_isspace_zero]
    have hmax : (IScalar.hcast .U32 core.num.I32.MAX).val = 2 ^ 31 - 1 := by rfl
    simp only [Bool.false_eq_true, ite_false, bind_ok, h0, bne_self_eq_false]
    split
    · next hgt =>
      rw [WP.spec_ok, ite_eq_right (by scalar_tac)]; rfl
    · next hgt =>
      have hle : tmp.val < 2 ^ 31 := by scalar_tac
      have hc := UScalar.hcast_inBounds_spec .I32 tmp (by scalar_tac)
      rw [lift_eq, WP.spec_ok] at hc
      rw [WP.spec_ok, ite_eq_left (by omega), Option.map_some, hc, h1]

theorem integer_value_dec (s : Slice U8) (h : IsDecimal s.val) :
    numbers.integer_value s ⦃ r => r.map (·.val) = strtoint32 s.val ⦄ := by
  obtain ⟨h1, h2⟩ := h
  unfold numbers.integer_value numbers.integer_value_loop0
  have h45 : byteAt s.val (0#usize).val ≠ 45#u8 := by
    intro e; rw [show (0#usize).val = 0 from rfl] at e; rw [e] at h1; exact absurd h1 (by decide)
  have h43 : byteAt s.val (0#usize).val ≠ 43#u8 := by
    intro e; rw [show (0#usize).val = 0 from rfl] at e; rw [e] at h1; exact absurd h1 (by decide)
  have h95 : byteAt s.val 0 ≠ 95#u8 := by
    intro e; rw [e] at h1; exact absurd h1 (by decide)
  have hlt : 0 < s.val.length := lt_of_byteAt_ne (by
    intro e; rw [e] at h1; exact absurd h1 (by decide))
  -- No letter follows a zero
  have hr : radixOf (byteAt s.val 1) = none := by
    cases hr : radixOf (byteAt s.val 1) with
    | none => rfl
    | some r =>
      obtain ⟨-, -, f3, f4, -, -, -⟩ := radixOf_facts hr
      rw [sepEnd_eq dec_zero, ite_eq_right (by simp [f3]), ite_eq_right (by simp [f4])] at h2
      rw [byteAt_of_le (by omega)] at hr; cases hr
  rw [strtoint32_dec (fun _ => hr)]
  have h1' : decdigit.has (byteAt s.val (0#usize).val) = true := h1
  reads [c_isspace_digit h1', base_match, Bool.false_eq_true, ite_false, h45, h43,
    uncurry_apply_pair]
  have hb : (if byteAt s.val (0#usize).val = 48#u8 then do
        let i2 ← 0#usize + 1#usize
        ok (baseOf (radixOf (byteAt s.val i2.val)))
      else ok (10#u32, 214748364#u32) : Result (U32 × U32)) = ok (10#u32, 214748364#u32) := by
    split
    · obtain ⟨i2, e, hi2⟩ := ok_of_spec (UScalar.add_spec (x := 0#usize) (y := 1#usize) (by scalar_tac))
      rw [e, bind_ok, hi2]
      rw [show (0#usize).val + (1#usize).val = 1 from rfl, hr]; rfl
    · rfl
  rw [hb]
  simp only [bind_ok, uncurry_apply_pair, bne_self_eq_false, Bool.false_eq_true, ite_false]
  have := integer_tail_spec s 10#u32 214748364#u32 0#usize (limit_of none) hlt
    (by
      rw [show (10#u32).val = 10 from rfl, isDigit_dec, show (0#usize).val = 0 from rfl,
        sepEnd_eq dec_zero, ite_eq_left h1]
      exact h2) (fun _ => h95)
  exact this

theorem integer_value_radix (s : Slice U8) {r : Radix} (h : IsRadix r s.val) :
    numbers.integer_value s ⦃ r => r.map (·.val) = strtoint32 s.val ⦄ := by
  obtain ⟨h0, h1, h2, h3⟩ := h
  have h0' : byteAt s.val (0#usize).val = 48#u8 := h0
  have hsp : numbers.c_isspace 48#u8 = ok false := c_isspace_digit (by decide)
  have h45 : (48#u8 = 45#u8) = False := by decide
  have h43 : (48#u8 = 43#u8) = False := by decide
  obtain ⟨i2, e, hi2⟩ := ok_of_spec (UScalar.add_spec (x := 0#usize) (y := 1#usize) (by scalar_tac))
  obtain ⟨i3, e3, hi3⟩ := ok_of_spec (UScalar.add_spec (x := 0#usize) (y := 2#usize) (by scalar_tac))
  have hi2 : i2.val = 1 := hi2
  have hi3 : i3.val = 2 := hi3
  have hb : (baseOf (some r)).1.val = r.base := by cases r <;> rfl
  have hb10 : ((baseOf (some r)).1 != 10#u32) = true := by cases r <;> decide
  have hv : strtoint32 s.val = valueOf r.base (s.val.drop 2) := by
    rw [show s.val = s.val.drop 0 from rfl, drop_eq_cons (i := 0) (by omega), h0,
      drop_eq_cons (i := 0 + 1) (by omega), strtoint32_radix h1]; rfl
  unfold numbers.integer_value numbers.integer_value_loop0
  reads [hsp, base_match, Bool.false_eq_true, ite_false, h0', h45, h43, ite_true,
    uncurry_apply_pair, e, e3, hi2, h1]
  have := integer_tail_spec s (baseOf (some r)).1 (baseOf (some r)).2 i3 (limit_of (some r))
    (by omega) (by rw [hb, isDigit_radix, hi3]; exact h3)
    (fun h10 => by rw [h10] at hb10; exact absurd hb10 (by decide))
  rw [hb, hi3] at this
  rw [hv]
  generalize baseOf (some r) = p at this hb10
  obtain ⟨base, limit⟩ := p
  simp only at hb10
  simp only [uncurry_apply_pair, hb10, ite_true, bind_ok]
  exact this

end ScanL.Numbers
