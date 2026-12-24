/-
The digits of the escapes `\ooo`, `\xhh`, `\uXXXX` and `\UXXXXXXXX`: what flex
chooses, and `strings::octal_value` and `strings::hex_value`.
-/
import PgLexer.Proofs.StringsFlex
import PgLexer.Proofs.Digits
open Aeneas Aeneas.Std Result pg_lexer Flex

namespace ScanL.Quoted

variable {src : List U8} {i : Nat}

/-- One more byte at the end of a slice. -/
theorem slice_snoc {l : List U8} {a b : Nat} (h1 : a ≤ b) (h2 : b < l.length) :
    slice l a (b + 1) = slice l a b ++ [byteAt l b] := by
  rw [← slice_append h1 (Nat.le_succ b), slice_cons (by omega) h2, slice_nil (Nat.le_refl _)]

/-! ### Hexadecimal -/

/-- `n` hexadecimal digits at `a`. -/
def HexRun (src : List U8) (a n : Nat) : Prop := ∀ k < n, hexdigit.has (byteAt src (a + k)) = true

theorem HexRun.lt {a n : Nat} (h : HexRun src a n) (h0 : 0 < n) : a + n ≤ src.length := by
  have := lt_of_byteAt_ne (hex_ne_zero (h (n - 1) (by omega)))
  omega

/-- Fewer than `n` hexadecimal digits at `a`, and then something else. -/
def HexShort (src : List U8) (a n : Nat) : Prop :=
  ∃ k < n, HexRun src a k ∧ hexdigit.has (byteAt src (a + k)) = false

theorem shift_or {v d : U32} (hv : v.val < 2 ^ 28) (hd : d.val < 16) {w : U32}
    (hw : w.val = v.val <<< (4#i32).toNat % U32.size) : (w ||| d).val = v.val * 16 + d.val := by
  have h1 : (4#i32).toNat = 4 := by decide
  have h2 : U32.size = 2 ^ 32 := by simp [U32.size, U32.numBits]
  rw [UScalar.val_or, hw, h1, h2, Nat.shiftLeft_eq, Nat.mod_eq_of_lt (by omega),
    ← Nat.shiftLeft_eq, ← Nat.shiftLeft_add_eq_or_of_lt (by omega), Nat.shiftLeft_eq]

theorem hex_value_loop_spec (s : Slice U8) (from_ digits : Usize) (value : U32) (i : Usize)
    (hs : s.val.length ≤ 2 ^ 30) (hd : digits.val ≤ 8) (hf : from_.val ≤ s.val.length + 8)
    (hi : i.val ≤ digits.val) (hr : HexRun s.val from_.val i.val)
    (hv : value.val = strtoul 16 (slice s.val from_.val (from_.val + i.val))) :
    strings.hex_value_loop s from_ digits value i ⦃ r =>
      match r with
      | some v => HexRun s.val from_.val digits.val ∧
          v.val = strtoul 16 (slice s.val from_.val (from_.val + digits.val))
      | none => HexShort s.val from_.val digits.val ⦄ := by
  unfold strings.hex_value_loop
  split
  · next hlt =>
    have hlt : i.val < digits.val := by scalar_tac
    step as ⟨w, hw⟩
    step as ⟨p, hp⟩
    reads []
    step with digit_value_spec as ⟨o, ho⟩
    rw [hp] at ho
    cases o with
    | none =>
      have ho : hexdigit.has (byteAt s.val (from_.val + i.val)) = false := by
        rw [← isDigit_16]; exact ho
      rw [branch_none, bind_ok]
      simp only [from_residual_none, WP.spec_ok]
      exact ⟨i.val, hlt, hr, ho⟩
    | some d =>
      obtain ⟨h1, h2⟩ := ho
      have h1 : hexdigit.has (byteAt s.val (from_.val + i.val)) = true := by
        rw [← isDigit_16]; exact h1
      rw [branch_some, bind_ok]
      dsimp only
      have h3 := lt_of_byteAt_ne (hex_ne_zero h1)
      have hvl : value.val < 16 ^ i.val := by
        have := strtoul_lt (base := 16) (slice s.val from_.val (from_.val + i.val))
          (fun c _ => digitVal_lt c)
        rw [slice_length (by omega), show from_.val + i.val - from_.val = i.val by omega] at this
        rw [hv]; exact this
      have hvl : value.val < 2 ^ 28 := by
        calc value.val < 16 ^ i.val := hvl
          _ ≤ 16 ^ 7 := Nat.pow_le_pow_right (by decide) (by omega)
          _ = 2 ^ 28 := by decide
      have hdl := digitVal_lt (byteAt s.val (from_.val + i.val))
      step as ⟨i1, hi1⟩
      refine hex_value_loop_spec s from_ digits _ i1 hs hd hf (by omega) ?_ ?_
      · intro k hk
        by_cases h : k = i.val
        · rw [h]; exact h1
        · exact hr k (by omega)
      · rw [shift_or hvl (by omega) hw, hi1, ← Nat.add_assoc, slice_snoc (by omega) h3,
          strtoul_append, ← hv, h2]
  · next hge =>
    have h : i.val = digits.val := by scalar_tac
    rw [WP.spec_ok]
    exact ⟨h ▸ hr, h ▸ hv⟩
termination_by digits.val - i.val
decreasing_by scalar_decr_tac

/-- `strings::hex_value` -/
theorem hex_value_spec (s : Slice U8) (from_ digits : Usize)
    (hs : s.val.length ≤ 2 ^ 30) (hd : digits.val ≤ 8) (hf : from_.val ≤ s.val.length + 8) :
    strings.hex_value s from_ digits ⦃ r =>
      match r with
      | some v => HexRun s.val from_.val digits.val ∧
          v.val = strtoul 16 (slice s.val from_.val (from_.val + digits.val))
      | none => HexShort s.val from_.val digits.val ⦄ :=
  hex_value_loop_spec s from_ digits 0#u32 0#usize hs hd hf (Nat.zero_le _)
    (fun k hk => absurd hk (Nat.not_lt_zero _))
    (congrArg (strtoul 16) (slice_nil (l := s.val) (Nat.le_refl from_.val))).symm

/-! ### `{xeunicode}` and `{xeunicodefail}` -/

/-- After `\u` or `\U` and `k` digits. -/
def uni (u : U8) (k : Nat) : List Nat := 92 :: u.val :: List.replicate k 97

/-- The letter and the number of digits after it. -/
def Letter (u : U8) (n : Nat) : Prop := u = 117#u8 ∧ n = 4 ∨ u = 85#u8 ∧ n = 8

/-- The start conditions that have the rules. -/
def Escapes (s : Start) : Prop := s = .xe ∨ s = .xeu

/-- The numbers of the two rules in each. -/
def uniRule : Start → Nat | .xe => 3 | _ => 0
def uniFail : Start → Nat | .xe => 4 | _ => 3

/-- What the proof needs to know about the state after `k` digits. -/
def uniStep (s : Start) (u : U8) (k : Nat) : Bool :=
  enters s (uni u k) hexdigit.has [s.after (uni u (k + 1))] &&
  dies s (uni u k) (fun b => !hexdigit.has b) && (s.after (uni u k)).accept == some (uniFail s)

def uniLast (s : Start) (u : U8) (n : Nat) : Bool :=
  dies s (uni u n) (fun _ => true) && (s.after (uni u n)).accept == some (uniRule s)

theorem uni_steps : ([Start.xe, .xeu].all fun s =>
    ((List.range 4).all (uniStep s 117#u8) && uniLast s 117#u8 4) &&
    ((List.range 8).all (uniStep s 85#u8) && uniLast s 85#u8 8)) = true := by decide +kernel

theorem uni_step {s : Start} {u : U8} {n k : Nat} (hs : Escapes s) (hu : Letter u n) (hk : k < n) :
    uniStep s u k = true := by
  have := uni_steps
  simp only [List.all_cons, List.all_nil, Bool.and_true, Bool.and_eq_true, List.all_eq_true,
    List.mem_range] at this
  obtain ⟨⟨⟨h1, -⟩, h2, -⟩, ⟨h3, -⟩, h4, -⟩ := this
  rcases hs with rfl | rfl <;> rcases hu with ⟨rfl, rfl⟩ | ⟨rfl, rfl⟩
  · exact h1 k hk
  · exact h2 k hk
  · exact h3 k hk
  · exact h4 k hk

theorem uni_last {s : Start} {u : U8} {n : Nat} (hs : Escapes s) (hu : Letter u n) :
    uniLast s u n = true := by
  have := uni_steps
  simp only [List.all_cons, List.all_nil, Bool.and_true, Bool.and_eq_true] at this
  obtain ⟨⟨⟨-, h1⟩, -, h2⟩, ⟨-, h3⟩, -, h4⟩ := this
  rcases hs with rfl | rfl <;> rcases hu with ⟨rfl, rfl⟩ | ⟨rfl, rfl⟩ <;> assumption

/-- The backslash, the letter and `k` digits. -/
theorem scan_uni {s : Start} {u : U8} {n : Nat} (hs : Escapes s) (hu : Letter u n)
    (h0 : byteAt src i = 92#u8) (h1 : byteAt src (i + 1) = u) (k : Nat) (hk : k ≤ n)
    (hr : HexRun src (i + 2) k) : ∃ best,
    choice s src i = scan (s.after (uni u k)) best (2 + k) (src.drop (i + 2 + k)) := by
  induction k with
  | zero =>
    have hu0 : u ≠ 0#u8 := by rcases hu with ⟨rfl, -⟩ | ⟨rfl, -⟩ <;> decide
    exact ⟨_, by rw [choice, scan_byte h0 (by decide), scan_byte h1 hu0]; rfl⟩
  | succ k ih =>
    obtain ⟨best, h2⟩ := ih (by omega) fun j hj => hr j (by omega)
    have h3 := hr k (Nat.lt_succ_self k)
    have h4 := uni_step hs hu (k := k) (by omega)
    simp only [uniStep, Bool.and_eq_true] at h4
    refine ⟨_, by
      rw [h2, scan_byte_in (lt_of_byteAt_ne (hex_ne_zero h3)), after_next,
        List.mem_singleton.1 (mem_of_enters h4.1.1 h3)]
      rfl⟩

theorem choice_unicode {s : Start} {u : U8} {n : Nat} (hs : Escapes s) (hu : Letter u n)
    (h0 : byteAt src i = 92#u8) (h1 : byteAt src (i + 1) = u) (hr : HexRun src (i + 2) n) :
    choice s src i = some (uniRule s, 2 + n) := by
  obtain ⟨best, h2⟩ := scan_uni hs hu h0 h1 n (Nat.le_refl _) hr
  have h3 := uni_last hs hu
  simp only [uniLast, Bool.and_eq_true, beq_iff_eq] at h3
  rw [h2, scan_dies h3.1 (fun _ => rfl), h3.2]; rfl

theorem choice_unicodefail {s : Start} {u : U8} {n : Nat} (hs : Escapes s) (hu : Letter u n)
    (h0 : byteAt src i = 92#u8) (h1 : byteAt src (i + 1) = u) (hr : HexShort src (i + 2) n) :
    ∃ m, choice s src i = some (uniFail s, m) ∧ 0 < m := by
  obtain ⟨k, hk, h2, h3⟩ := hr
  obtain ⟨best, h4⟩ := scan_uni hs hu h0 h1 k (by omega) h2
  have h5 := uni_step hs hu hk
  simp only [uniStep, Bool.and_eq_true, beq_iff_eq] at h5
  refine ⟨2 + k, ?_, by omega⟩
  rw [h4, scan_dies h5.1.2 (fun _ => by rw [h3]; rfl), h5.2]; rfl

/-! ### `{xeoctesc}` -/

/-- After the backslash and `k` octal digits. -/
def oct (k : Nat) : List Nat := 92 :: List.replicate k 48

theorem oct_enters : ∀ k < 3,
    enters .xe (oct k) octdigit.has [Start.xe.after (oct (k + 1))] = true := by decide +kernel

theorem oct_dies : ∀ k < 4, 0 < k →
    dies .xe (oct k) (fun b => k == 3 || !octdigit.has b) = true ∧
    (Start.xe.after (oct k)).accept = some 6 := by decide +kernel

theorem oct_ne_zero {b : U8} (h : octdigit.has b = true) : b ≠ 0#u8 := by
  rintro rfl; exact absurd h (by decide)

/-- `{xeoctesc}` with `m` digits at `a`, whose value is `v`. -/
structure Octal (src : List U8) (a m v : Nat) : Prop where
  pos : 0 < m
  le : a + m ≤ src.length
  max : m ≤ 3
  value : v = strtoul 8 (slice src a (a + m))
  choice : ∀ i, i + 1 = a → byteAt src i = 92#u8 → choice .xe src i = some (6, 1 + m)

theorem octal_value_loop_spec (s : Slice U8) (from_ : Usize) (value : U32) (e : Usize)
    (hs : s.val.length ≤ 2 ^ 30) (he : from_.val ≤ e.val) (hm : e.val ≤ from_.val + 3)
    (hl : e.val ≤ s.val.length)
    (h0 : e.val = from_.val → octdigit.has (byteAt s.val e.val) = true)
    (hv : value.val = strtoul 8 (slice s.val from_.val e.val))
    (hlt : value.val < 8 ^ (e.val - from_.val))
    (hc : ∀ i, i + 1 = from_.val → byteAt s.val i = 92#u8 → ∃ best, choice .xe s.val i =
      scan (Start.xe.after (oct (e.val - from_.val))) best (1 + (e.val - from_.val))
        (s.val.drop e.val)) :
    strings.octal_value_loop s from_ value e ⦃ (v, e') =>
      ∃ m, e'.val = from_.val + m ∧ Octal s.val from_.val m v.val ⦄ := by
  unfold strings.octal_value_loop
  step as ⟨i1, hi1⟩
  /- The end: `e - from` digits, and no more. -/
  have done_ : e.val ≠ from_.val →
      (e.val = from_.val + 3 ∨ octdigit.has (byteAt s.val e.val) = false) →
      ∃ m, e.val = from_.val + m ∧ Octal s.val from_.val m value.val := by
    intro h1 h2
    obtain ⟨h3, h4⟩ := oct_dies (e.val - from_.val) (by omega) (by omega)
    refine ⟨e.val - from_.val, by omega, by omega, by omega, by omega, ?_, fun i hi hb => ?_⟩
    · rw [show from_.val + (e.val - from_.val) = e.val by omega]; exact hv
    · obtain ⟨best, h5⟩ := hc i hi hb
      rw [h5, scan_dies h3 (fun _ => ?_), h4]
      · rfl
      · rcases h2 with h2 | h2
        · have : e.val - from_.val = 3 := by omega
          simp [this]
        · simp [h2]
  split
  · next hlt3 =>
    have hlt3 : e.val < from_.val + 3 := by scalar_tac
    reads []
    step with digit_value_spec as ⟨o, ho⟩
    cases o with
    | none =>
      have ho : octdigit.has (byteAt s.val e.val) = false := by rw [← isDigit_8]; exact ho
      rw [WP.spec_ok]
      exact done_ (fun h => by rw [h0 h] at ho; cases ho) (.inr ho)
    | some d =>
      obtain ⟨h1, h2⟩ := ho
      have hd : digitVal (byteAt s.val e.val) < 8 := by
        simp only [isDigit, Bool.and_eq_true, decide_eq_true_eq] at h1; exact h1.2
      have h1 : octdigit.has (byteAt s.val e.val) = true := by rw [← isDigit_8]; exact h1
      have h3 := lt_of_byteAt_ne (oct_ne_zero h1)
      have hv2 : value.val < 64 := by
        calc value.val < 8 ^ (e.val - from_.val) := hlt
          _ ≤ 8 ^ 2 := Nat.pow_le_pow_right (by decide) (by omega)
          _ = 64 := by decide
      step as ⟨v1, hv1⟩
      step as ⟨v2, hv2'⟩
      step as ⟨e1, he1⟩
      refine octal_value_loop_spec s from_ v2 e1 hs (by omega) (by omega) (by omega) (by omega)
        ?_ ?_ ?_
      · rw [hv2', hv1, he1, h2, slice_snoc he h3, strtoul_append, ← hv]
      · rw [show e1.val - from_.val = (e.val - from_.val) + 1 by omega, Nat.pow_succ]
        omega
      · intro i hi hb
        obtain ⟨best, h4⟩ := hc i hi hb
        have h5 := oct_enters (e.val - from_.val) (by omega)
        rw [h4, scan_byte_in h3, after_next, List.mem_singleton.1 (mem_of_enters h5 h1), he1,
          show e.val + 1 - from_.val = e.val - from_.val + 1 by omega]
        exact ⟨_, rfl⟩
  · next hge =>
    have hge : from_.val + 3 ≤ e.val := by scalar_tac
    rw [WP.spec_ok]
    exact done_ (by omega) (.inl (by omega))
termination_by from_.val + 3 - e.val
decreasing_by scalar_decr_tac

/-- `strings::octal_value` -/
theorem octal_value_spec (s : Slice U8) (from_ : Usize) (hs : s.val.length ≤ 2 ^ 30)
    (h0 : octdigit.has (byteAt s.val from_.val) = true) :
    strings.octal_value s from_ ⦃ (v, e) =>
      ∃ m, e.val = from_.val + m ∧ Octal s.val from_.val m v.val ⦄ := by
  have hlt := lt_of_byteAt_ne (oct_ne_zero h0)
  refine octal_value_loop_spec s from_ 0#u32 from_ hs (Nat.le_refl _) (by omega) (by omega)
    (fun _ => h0) (congrArg (strtoul 8) (slice_nil (l := s.val) (Nat.le_refl from_.val))).symm
    (by rw [Nat.sub_self]; decide) fun i hi hb => ?_
  rw [Nat.sub_self]
  exact ⟨_, by rw [choice, scan_byte hb (by decide), hi]; rfl⟩

end ScanL.Quoted
