/-
What the programs of Cert/Check.lean compute.
-/
import PgDriver.Cert.Check

namespace Cert

@[simp] theorem sel_eq {α : Type} (c : Bool) (a b : α) : sel c a b = if c then a else b := by
  cases c <;> rfl

@[simp] theorem force_eq (x : Nat) (p : Nat → Bool) : force x p = p x := by cases x <;> rfl

theorem sel_pos {α : Type} {c : Bool} {a b : α} (h : c = true) : sel c a b = a := by subst h; rfl

theorem sel_neg {α : Type} {c : Bool} {a b : α} (h : ¬ c = true) : sel c a b = b := by
  cases c with
  | false => rfl
  | true => exact absurd rfl h

theorem ble_iff {a b : Nat} : Nat.ble a b = true ↔ a ≤ b := by rw [Nat.ble_eq]

theorem beq_iff {a b : Nat} : Nat.beq a b = true ↔ a = b := by rw [Nat.beq_eq]

theorem sel_and {c a : Bool} : sel c a false = true ↔ c = true ∧ a = true := by
  cases c <;> simp

/-! ### Digits -/

theorem digit_eq (w x i : Nat) : digit w x i = (x >>> (w * i)) % 2 ^ w := rfl

theorem testBit_digit (w x i b : Nat) :
    (digit w x i).testBit b = (decide (b < w) && x.testBit (w * i + b)) := by
  rw [digit_eq, Nat.testBit_mod_two_pow, Nat.testBit_shiftRight]

theorem digit_lt (w x i : Nat) : digit w x i < 2 ^ w := Nat.mod_lt _ (Nat.two_pow_pos w)

theorem digit_zero (w x : Nat) : digit w x 0 = x % 2 ^ w := by simp [digit_eq]

theorem digit_shiftRight (w x j i : Nat) : digit w (x >>> (w * j)) i = digit w x (j + i) := by
  apply Nat.eq_of_testBit_eq; intro b
  simp only [testBit_digit, Nat.testBit_shiftRight, Nat.mul_add, Nat.add_assoc]

/-- A digit of a digit. -/
theorem digit_digit (w x n j i : Nat) (h : i < n) :
    digit w (digit (w * n) x j) i = digit w x (n * j + i) := by
  apply Nat.eq_of_testBit_eq; intro b
  simp only [testBit_digit]
  by_cases hb : b < w
  · have : w * i + b < w * n := by
      calc w * i + b < w * i + w := by omega
        _ = w * (i + 1) := by rw [Nat.mul_add, Nat.mul_one]
        _ ≤ w * n := Nat.mul_le_mul_left w h
    simp only [hb, this, decide_true, Bool.true_and]
    congr 1; rw [Nat.mul_add, Nat.mul_assoc]; omega
  · simp [hb]

/-! ### Loops -/

theorem scan_spec (w : Nat) (p : Nat → Nat → Nat → Bool) (n : Nat) : ∀ i x y,
    scan w p n i x y = true → ∀ j < n, p (i + j) (digit w x j) (digit w y j) = true := by
  induction n with
  | zero => intro i x y _ j hj; omega
  | succ n ih =>
    intro i x y h j hj
    obtain ⟨h0, h1⟩ := sel_and.mp h
    cases j with
    | zero => rw [digit_zero, digit_zero]; exact h0
    | succ j =>
      have := ih _ _ _ h1 j (by omega)
      have e (x : Nat) : digit w (Nat.shiftRight x w) j = digit w x (j + 1) := by
        have := digit_shiftRight w x 1 j
        rwa [Nat.mul_one, Nat.add_comm 1 j] at this
      rw [e, e] at this
      rwa [show i + (j + 1) = Nat.succ i + j by omega]

theorem halves_spec (v w : Nat) (p : Nat → Nat → Nat → Bool) (k : Nat) : ∀ i x y,
    halves v w p k i x y = true → ∀ j < 2 ^ k, p (i + j) (digit v x j) (digit w y j) = true := by
  induction k with
  | zero =>
    intro i x y h j hj
    obtain rfl : j = 0 := by simpa using hj
    rw [digit_zero, digit_zero]; exact h
  | succ k ih =>
    intro i x y h j hj
    obtain ⟨h0, h1⟩ := sel_and.mp h
    by_cases hk : j < 2 ^ k
    · have := ih _ _ _ h0 j hk
      have e (v x : Nat) : digit v (Nat.mod x (Nat.pow 2 (Nat.mul v (Nat.pow 2 k)))) j = digit v x j := by
        have := digit_digit v x (2 ^ k) 0 j hk
        rwa [digit_zero, Nat.mul_zero, Nat.zero_add] at this
      rwa [e, e] at this
    · have := ih _ _ _ h1 (j - 2 ^ k) (by rw [Nat.pow_succ] at hj; omega)
      have e (v x : Nat) :
          digit v (Nat.shiftRight x (Nat.mul v (Nat.pow 2 k))) (j - 2 ^ k) = digit v x j := by
        have := digit_shiftRight v x (2 ^ k) (j - 2 ^ k)
        rwa [show 2 ^ k + (j - 2 ^ k) = j by omega] at this
      rw [e, e] at this
      rwa [show i + j = Nat.add i (Nat.pow 2 k) + (j - 2 ^ k) by
        show i + j = i + 2 ^ k + (j - 2 ^ k); omega]

/-! ### Sets of bits -/

theorem subset_iff {a b : Nat} : subset a b = true ↔ ∀ i, a.testBit i = true → b.testBit i = true := by
  constructor
  · intro h i ha
    have h : a &&& b = a := Nat.eq_of_beq_eq_true h
    have := congrArg (·.testBit i) h
    simp only [Nat.testBit_and, ha, Bool.true_and] at this
    exact this
  · intro h
    suffices e : a &&& b = a by
      show Nat.beq (a &&& b) a = true
      rw [e]; exact Nat.beq_refl a
    apply Nat.eq_of_testBit_eq; intro i
    rw [Nat.testBit_and]
    cases ha : a.testBit i with
    | false => rfl
    | true => rw [h i ha]; rfl

theorem subset_trans {a b c : Nat} (h : subset a b = true) (h' : subset b c = true) :
    subset a c = true :=
  subset_iff.mpr fun i hi => subset_iff.mp h' i (subset_iff.mp h i hi)

end Cert
