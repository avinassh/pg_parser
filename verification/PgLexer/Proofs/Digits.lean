/-
`numbers::digit_value`, which the numbers and the escapes of a string use.
-/
import PgLexer.Proofs.Machine
open Aeneas Aeneas.Std Result pg_lexer Flex

namespace ScanL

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

theorem digitVal_lt (b : U8) : digitVal b < 16 := by
  unfold digitVal; split_ifs <;> omega

theorem isDigit_16 (b : U8) : isDigit 16 b = hexdigit.has b := by
  simp [isDigit, digitVal_lt]

theorem isDigit_8 : ∀ b : U8, isDigit 8 b = octdigit.has b := by each_byte

/-- One more digit. -/
theorem strtoul_append (base : Nat) (l : List U8) (c : U8) :
    strtoul base (l ++ [c]) = strtoul base l * base + digitVal c := by
  simp [strtoul, List.foldl_append]

/-- `n` digits make a number of `n` digits. -/
theorem strtoul_lt {base : Nat} (l : List U8)
    (h : ∀ c ∈ l, digitVal c < base) : strtoul base l < base ^ l.length := by
  induction l using List.reverseRecOn with
  | nil => simp [strtoul]
  | append_singleton l c ih =>
    have h1 := ih fun c hc => h c (by simp [hc])
    have h2 := h c (by simp)
    rw [strtoul_append, List.length_append, List.length_singleton, Nat.pow_succ]
    calc strtoul base l * base + digitVal c < strtoul base l * base + base := by omega
      _ = (strtoul base l + 1) * base := by rw [Nat.add_mul, Nat.one_mul]
      _ ≤ _ := Nat.mul_le_mul_right _ h1

end ScanL
