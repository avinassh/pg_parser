/-
`encoding.rs`: UTF-8, as wchar.c and pg_wchar.h have it. The lemmas that only
this file needs are in the namespace `Enc`.
-/
import PgLexer.Proofs.Token
open Aeneas Aeneas.Std Result pg_lexer Flex
set_option linter.auxLemma false

namespace ScanL

/-! ### `utf8_mblen` -/

/-- The length of the character that a byte starts, as the Rust code finds it. -/
def Enc.mblenVal (b : U8) : Nat :=
  if b &&& 128#u8 = 0#u8 then 1
  else if b &&& 224#u8 = 192#u8 then 2
  else if b &&& 240#u8 = 224#u8 then 3
  else if b &&& 248#u8 = 240#u8 then 4
  else 1

theorem Enc.mblenVal_eq (b : U8) : Enc.mblenVal b = utf_mblen b := by revert b; each_byte

/-- `encoding::utf8_mblen` -/
theorem utf8_mblen_spec (b : U8) : encoding.utf8_mblen b ⦃ r => r.val = utf_mblen b ⦄ := by
  rw [← Enc.mblenVal_eq]
  unfold encoding.utf8_mblen Enc.mblenVal
  simp only [lift_eq, bind_ok]
  split
  · simp
  split
  · simp
  split
  · simp
  split <;> simp

/-! ### Code points and surrogates -/

theorem is_valid_codepoint_eq (c : U32) :
    encoding.is_valid_codepoint c = ok (decide (0 < c.val ∧ c.val ≤ 0x10FFFF)) := by
  unfold encoding.is_valid_codepoint
  split
  · next h =>
    have h : 0 < c.val := by scalar_tac
    congr 1
    by_cases h2 : c.val ≤ 0x10FFFF
    · have : c ≤ 1114111#u32 := by scalar_tac
      simp [h, h2, this]
    · have : ¬ c ≤ 1114111#u32 := by scalar_tac
      simp [h2, this]
  · next h =>
    have h : ¬ 0 < c.val := by scalar_tac
    simp [h]

theorem is_utf16_surrogate_first_eq (c : U32) :
    encoding.is_utf16_surrogate_first c = ok (is_utf16_surrogate_first c.val) := by
  unfold encoding.is_utf16_surrogate_first is_utf16_surrogate_first
  split
  · next h =>
    have h : 0xD800 ≤ c.val := by scalar_tac
    split
    · next h2 =>
      have h2 : c.val ≤ 0xDBFF := by scalar_tac
      simp [h, h2]
    · next h2 =>
      have h2 : ¬ c.val ≤ 0xDBFF := by scalar_tac
      simp [h2]
  · next h =>
    have h : ¬ 0xD800 ≤ c.val := by scalar_tac
    simp [h]

theorem is_utf16_surrogate_second_eq (c : U32) :
    encoding.is_utf16_surrogate_second c = ok (is_utf16_surrogate_second c.val) := by
  unfold encoding.is_utf16_surrogate_second is_utf16_surrogate_second
  split
  · next h =>
    have h : 0xDC00 ≤ c.val := by scalar_tac
    split
    · next h2 =>
      have h2 : c.val ≤ 0xDFFF := by scalar_tac
      simp [h, h2]
    · next h2 =>
      have h2 : ¬ c.val ≤ 0xDFFF := by scalar_tac
      simp [h2]
  · next h =>
    have h : ¬ 0xDC00 ≤ c.val := by scalar_tac
    simp [h]

theorem surrogate_pair_to_codepoint_spec (a b : U32) :
    encoding.surrogate_pair_to_codepoint a b
      ⦃ r => r.val = surrogate_pair_to_codepoint a.val b.val ⦄ := by
  unfold encoding.surrogate_pair_to_codepoint surrogate_pair_to_codepoint
  have h1 : (a &&& 1023#u32).val = a.val % 1024 := by
    simp only [UScalar.val_and]
    exact Nat.and_two_pow_sub_one_eq_mod a.val 10
  have h2 : (b &&& 1023#u32).val = b.val % 1024 := by
    simp only [UScalar.val_and]
    exact Nat.and_two_pow_sub_one_eq_mod b.val 10
  simp only [lift_eq, bind_ok]
  step as ⟨i1, hi1⟩
  step as ⟨i2, hi2⟩
  step as ⟨r, hr⟩
  have h3 : a.val % 1024 < 1024 := Nat.mod_lt _ (by decide)
  rw [hr, hi2, hi1, h1, h2, Nat.shiftLeft_eq, Nat.mod_eq_of_lt (by scalar_tac)]

/-! ### `push_utf8` -/

/-- The lowest `k` bits, as a byte. -/
theorem Enc.low_bits (n : U32) (k : Nat) (hk : k ≤ 8) (m : U32) (hm : m.val = 2 ^ k - 1) :
    (UScalar.cast .U8 (n &&& m) : U8) = ⟨BitVec.ofNat 8 (n.val % 2 ^ k)⟩ := by
  have h1 : (n &&& m).val = n.val % 2 ^ k := by
    simp only [UScalar.val_and, hm]
    exact Nat.and_two_pow_sub_one_eq_mod n.val k
  have h : n.val % 2 ^ k < 256 := lt_of_lt_of_le (Nat.mod_lt _ (Nat.two_pow_pos k))
    (le_trans (Nat.pow_le_pow_right (by decide) hk) (by decide))
  apply UScalar.eq_of_val_eq
  rw [UScalar.cast_val_eq, h1]
  show _ = (BitVec.ofNat 8 (n.val % 2 ^ k)).toNat
  rw [BitVec.toNat_ofNat]
  rfl

/-- The low six bits, after `0b10`. -/
theorem Enc.cont_byte (n : U32) :
    (128#u8 ||| UScalar.cast .U8 (n &&& 63#u32)) = (⟨BitVec.ofNat 8 (0x80 + n.val % 0x40)⟩ : U8) := by
  rw [Enc.low_bits n 6 (by decide) 63#u32 rfl]
  have h : n.val % 2 ^ 6 < 64 := Nat.mod_lt _ (by decide)
  show _ = (⟨BitVec.ofNat 8 (0x80 + n.val % 2 ^ 6)⟩ : U8)
  generalize n.val % 2 ^ 6 = m at h
  revert m
  decide +kernel

/-- The first byte of a character of two, three and four bytes. -/
theorem Enc.lead_byte2 (n : U32) (h : n.val < 32) :
    (192#u8 ||| UScalar.cast .U8 (n &&& 31#u32)) = (⟨BitVec.ofNat 8 (0xC0 + n.val)⟩ : U8) := by
  rw [Enc.low_bits n 5 (by decide) 31#u32 rfl, Nat.mod_eq_of_lt (by simpa using h)]
  generalize n.val = m at h
  revert m
  decide +kernel

theorem Enc.lead_byte3 (n : U32) (h : n.val < 16) :
    (224#u8 ||| UScalar.cast .U8 (n &&& 15#u32)) = (⟨BitVec.ofNat 8 (0xE0 + n.val)⟩ : U8) := by
  rw [Enc.low_bits n 4 (by decide) 15#u32 rfl, Nat.mod_eq_of_lt (by simpa using h)]
  generalize n.val = m at h
  revert m
  decide +kernel

theorem Enc.lead_byte4 (n : U32) (h : n.val < 8) :
    (240#u8 ||| UScalar.cast .U8 (n &&& 7#u32)) = (⟨BitVec.ofNat 8 (0xF0 + n.val)⟩ : U8) := by
  rw [Enc.low_bits n 3 (by decide) 7#u32 rfl, Nat.mod_eq_of_lt (by simpa using h)]
  generalize n.val = m at h
  revert m
  decide +kernel

/-- `Vec::extend_from_slice` of bytes. -/
theorem Enc.extend_spec (v : alloc.vec.Vec U8) (s : Slice U8)
    (h : v.val.length + s.val.length ≤ Usize.max) :
    alloc.vec.Vec.extend_from_slice core.clone.CloneU8 v s ⦃ r => r.val = v.val ++ s.val ⦄ := by
  unfold alloc.vec.Vec.extend_from_slice
  rw [dite_eq_left (show v.length + s.length ≤ Usize.max from h)]
  have hc := List.clone_spec (clone := core.clone.CloneU8.clone) (l := s.val) (by intro x _; rfl)
  refine WP.spec_bind hc ?_
  intro l h1
  refine (WP.spec_ok _).2 ?_
  simp [h1.1]

/-- `c >> n` divides by `2 ^ n`. -/
theorem Enc.shr_val (c : U32) (k : I32) (n : Nat) (hk : k.val = n) (hn : n < 32) :
    c >>> k ⦃ r => r.val = c.val / 2 ^ n ⦄ := by
  step as ⟨r, hr⟩
  rw [hr, hk, Int.toNat_natCast, Nat.shiftRight_eq_div_pow]

/-- `encoding::push_utf8` -/
theorem push_utf8_spec (c : U32) (out : alloc.vec.Vec U8) (hc : c.val ≤ 0x10FFFF)
    (h : out.val.length + 4 < 2 ^ 32) :
    encoding.push_utf8 c out ⦃ r => r.val = out.val ++ unicode_to_utf8 c.val ⦄ := by
  have hmax : 2 ^ 32 - 1 ≤ Usize.max := by scalar_tac
  unfold encoding.push_utf8 unicode_to_utf8
  simp only [lift_eq, bind_ok]
  split
  · next h1 =>
    have h1 : c.val ≤ 0x7F := by scalar_tac
    rw [ite_eq_left h1]
    refine WP.spec_mono (alloc.vec.Vec.push_spec out _ (by omega)) ?_
    intro r hr
    rw [hr]
    congr 2
  next h1 =>
  have h1 : ¬ c.val ≤ 0x7F := by scalar_tac
  rw [ite_eq_right h1]
  split
  · next h2 =>
    have h2 : c.val ≤ 0x7FF := by scalar_tac
    rw [ite_eq_left h2]
    obtain ⟨i, hi, hv⟩ := ok_of_spec (Enc.shr_val c 6#i32 6 rfl (by decide))
    rw [hi, bind_ok, Enc.lead_byte2 i (by omega), Enc.cont_byte]
    refine WP.spec_mono (Enc.extend_spec out _ (by show _ + 2 ≤ _; omega)) ?_
    intro r hr
    rw [hr, hv]
    rfl
  next h2 =>
  have h2 : ¬ c.val ≤ 0x7FF := by scalar_tac
  rw [ite_eq_right h2]
  split
  · next h3 =>
    have h3 : c.val ≤ 0xFFFF := by scalar_tac
    rw [ite_eq_left h3]
    obtain ⟨i, hi, hv⟩ := ok_of_spec (Enc.shr_val c 12#i32 12 rfl (by decide))
    obtain ⟨i', hi', hv'⟩ := ok_of_spec (Enc.shr_val c 6#i32 6 rfl (by decide))
    rw [hi, bind_ok, hi', bind_ok, Enc.lead_byte3 i (by omega), Enc.cont_byte, Enc.cont_byte]
    refine WP.spec_mono (Enc.extend_spec out _ (by show _ + 3 ≤ _; omega)) ?_
    intro r hr
    rw [hr, hv, hv']
    rfl
  · next h3 =>
    have h3 : ¬ c.val ≤ 0xFFFF := by scalar_tac
    rw [ite_eq_right h3]
    obtain ⟨i, hi, hv⟩ := ok_of_spec (Enc.shr_val c 18#i32 18 rfl (by decide))
    obtain ⟨i', hi', hv'⟩ := ok_of_spec (Enc.shr_val c 12#i32 12 rfl (by decide))
    obtain ⟨i'', hi'', hv''⟩ := ok_of_spec (Enc.shr_val c 6#i32 6 rfl (by decide))
    rw [hi, bind_ok, hi', bind_ok, hi'', bind_ok, Enc.lead_byte4 i (by omega), Enc.cont_byte, Enc.cont_byte,
      Enc.cont_byte]
    refine WP.spec_mono (Enc.extend_spec out _ (by show _ + 4 ≤ _; omega)) ?_
    intro r hr
    rw [hr, hv, hv', hv'']
    rfl

/-! ### `utf8_islegal` -/

/-- `encoding::is_continuation` -/
theorem Enc.is_continuation_eq (b : U8) :
    encoding.is_continuation b = ok (decide (0x80 ≤ b.val ∧ b.val ≤ 0xBF)) := by
  unfold encoding.is_continuation
  split
  · next h =>
    have h : 0x80 ≤ b.val := by scalar_tac
    split
    · next h2 =>
      have h2 : b.val ≤ 0xBF := by scalar_tac
      simp [h, h2]
    · next h2 =>
      have h2 : ¬ b.val ≤ 0xBF := by scalar_tac
      simp [h2]
  · next h =>
    have h : ¬ 0x80 ≤ b.val := by scalar_tac
    simp [h]

/-- The bytes that no character starts with, `0x80..=0xC1 | 0xF5..=0xFF` in
the Rust code. -/
def Enc.badLead (b : U8) : Bool := decide (0x80 ≤ b.val ∧ b.val ≤ 0xC1 ∨ 0xF5 ≤ b.val)

theorem Enc.lead_eq (b : U8) :
    (if 128#u8 <= b then
      if b <= 193#u8 then ok true
      else if 245#u8 <= b then if b <= 255#u8 then ok true else ok false else ok false
    else if 245#u8 <= b then if b <= 255#u8 then ok true else ok false else ok false : Result Bool)
      = ok (Enc.badLead b) := by
  unfold Enc.badLead
  have h0 : b.val ≤ 255 := by scalar_tac
  have h1 : (128#u8 ≤ b) = (0x80 ≤ b.val) := by simp
  have h2 : (b ≤ 193#u8) = (b.val ≤ 0xC1) := by simp
  have h3 : (245#u8 ≤ b) = (0xF5 ≤ b.val) := by simp
  have h4 : (b ≤ 255#u8) = (b.val ≤ 255) := by simp
  simp only [h1, h2, h3, h4]
  generalize b.val = n at *
  split <;> [split; skip] <;> [skip; split; split] <;> simp <;> omega

/-- What the Rust code asks of the second byte. -/
def Enc.second (lead a : U8) : Bool :=
  if lead = 224#u8 then decide (0xA0 ≤ a.val ∧ a.val ≤ 0xBF)
  else if lead = 237#u8 then decide (0x80 ≤ a.val ∧ a.val ≤ 0x9F)
  else if lead = 240#u8 then decide (0x90 ≤ a.val ∧ a.val ≤ 0xBF)
  else if lead = 244#u8 then decide (0x80 ≤ a.val ∧ a.val ≤ 0x8F)
  else decide (0x80 ≤ a.val ∧ a.val ≤ 0xBF)

/-- `matches!(a, lo..=hi)` -/
theorem Enc.between (a : U8) (lo hi : U8) :
    (if lo <= a then if a <= hi then ok true else ok false else ok false : Result Bool)
      = ok (decide (lo.val ≤ a.val ∧ a.val ≤ hi.val)) := by
  have h1 : (lo ≤ a) = (lo.val ≤ a.val) := by simp
  have h2 : (a ≤ hi) = (a.val ≤ hi.val) := by simp
  simp only [h1, h2]
  split
  · split <;> simp [*]
  · simp [*]

/-- The Rust code's `match lead`, on the second byte. -/
theorem Enc.second_eq (lead a : U8) :
    encoding.utf8_islegal.match_4 (fun _ => Result Bool) lead
      (fun _ => if 160#u8 <= a then if a <= 191#u8 then ok true else ok false else ok false)
      (fun _ => if 128#u8 <= a then if a <= 159#u8 then ok true else ok false else ok false)
      (fun _ => if 144#u8 <= a then if a <= 191#u8 then ok true else ok false else ok false)
      (fun _ => if 128#u8 <= a then if a <= 143#u8 then ok true else ok false else ok false)
      (fun _ => encoding.is_continuation a) = ok (Enc.second lead a) := by
  simp only [Enc.between, Enc.is_continuation_eq]
  unfold Enc.second
  split
  · rfl
  · rfl
  · rfl
  · rfl
  · next h1 h2 h3 h4 =>
    have h1 : ¬ lead = 224#u8 := h1
    have h2 : ¬ lead = 237#u8 := h2
    have h3 : ¬ lead = 240#u8 := h3
    have h4 : ¬ lead = 244#u8 := h4
    rw [ite_eq_right h1, ite_eq_right h2, ite_eq_right h3, ite_eq_right h4]

/-- What the Rust code computes for a character of `l` bytes. -/
def Enc.legal (s : List U8) : Bool :=
  (s.length < 4 || decide (0x80 ≤ (byteAt s 3).val ∧ (byteAt s 3).val ≤ 0xBF))
    && (s.length < 3 || decide (0x80 ≤ (byteAt s 2).val ∧ (byteAt s 2).val ≤ 0xBF))
    && (s.length < 2 || Enc.second (byteAt s 0) (byteAt s 1))
    && !Enc.badLead (byteAt s 0)

/-- `encoding::utf8_islegal`, for the lengths that it is called with. -/
theorem Enc.islegal_eq (s : Slice U8) (h0 : 0 < s.val.length) (h4 : s.val.length ≤ 4) :
    encoding.utf8_islegal s = ok (Enc.legal s.val) := by
  have hcases : s.val.length = 1 ∨ s.val.length = 2 ∨ s.val.length = 3 ∨ s.val.length = 4 := by omega
  have e0 : (0#usize : Usize).val = 0 := rfl
  have e1 : (1#usize : Usize).val = 1 := rfl
  have e2 : (2#usize : Usize).val = 2 := rfl
  have e3 : (3#usize : Usize).val = 3 := rfl
  unfold encoding.utf8_islegal Enc.legal
  rcases hcases with h | h | h | h
  · have hl : Slice.len s = 1#usize := UScalar.eq_of_val_eq (by simp [h])
    simp only [hl, h]
    simp +decide only [ite_false, byte_at_eq, bind_ok, e0]
    simp only [Enc.lead_eq, bind_ok]
    simp
  · have hl : Slice.len s = 2#usize := UScalar.eq_of_val_eq (by simp [h])
    simp only [hl, h]
    simp +decide only [ite_false, ite_true, byte_at_eq, bind_ok, e0, e1]
    rw [Enc.second_eq, bind_ok, Enc.lead_eq, bind_ok]
    cases Enc.second (byteAt s.val 0) (byteAt s.val 1) <;> simp
  · have hl : Slice.len s = 3#usize := UScalar.eq_of_val_eq (by simp [h])
    simp only [hl, h]
    simp +decide only [ite_false, ite_true, byte_at_eq, bind_ok, e0, e1, e2]
    rw [Enc.second_eq, bind_ok, Enc.lead_eq, bind_ok, Enc.is_continuation_eq, bind_ok]
    cases Enc.second (byteAt s.val 0) (byteAt s.val 1) <;>
    cases decide (0x80 ≤ (byteAt s.val 2).val ∧ (byteAt s.val 2).val ≤ 0xBF) <;> simp
  · have hl : Slice.len s = 4#usize := UScalar.eq_of_val_eq (by simp [h])
    simp only [hl, h]
    simp +decide only [ite_false, ite_true, byte_at_eq, bind_ok, e0, e1, e2, e3]
    rw [Enc.second_eq, bind_ok, Enc.lead_eq, bind_ok, Enc.is_continuation_eq, bind_ok,
      Enc.is_continuation_eq, bind_ok]
    cases Enc.second (byteAt s.val 0) (byteAt s.val 1) <;>
    cases decide (0x80 ≤ (byteAt s.val 3).val ∧ (byteAt s.val 3).val ≤ 0xBF) <;>
    cases decide (0x80 ≤ (byteAt s.val 2).val ∧ (byteAt s.val 2).val ≤ 0xBF) <;> simp

/-- What the length of a character says about its first byte. -/
theorem Enc.mblen_range (a : U8) :
    (utf_mblen a = 1 ∧ (a.val < 0xC0 ∨ 0xF8 ≤ a.val)) ∨ (utf_mblen a = 2 ∧ 0xC0 ≤ a.val ∧ a.val < 0xE0)
      ∨ (utf_mblen a = 3 ∧ 0xE0 ≤ a.val ∧ a.val < 0xF0) ∨ (utf_mblen a = 4 ∧ 0xF0 ≤ a.val ∧ a.val < 0xF8) := by
  unfold utf_mblen
  split <;> [skip; split <;> [skip; split <;> [skip; split]]] <;> simp <;> omega

/-- For as many bytes as its first asks for, it is the C's `pg_utf8_islegal`. -/
theorem Enc.legal_eq (l : List U8) (h : l.length = utf_mblen (byteAt l 0)) :
    Enc.legal l = utf8_islegal l := by
  have hr := Enc.mblen_range (byteAt l 0)
  have hv : ∀ (x : U8) (n : Nat) (hn : n < 256), (x = ⟨BitVec.ofNat 8 n⟩) ↔ x.val = n := by
    intro x n hn
    constructor
    · rintro rfl
      show (BitVec.ofNat 8 n).toNat = n
      rw [BitVec.toNat_ofNat]
      exact Nat.mod_eq_of_lt hn
    · intro h
      apply UScalar.eq_of_val_eq
      rw [h]
      show _ = (BitVec.ofNat 8 n).toNat
      rw [BitVec.toNat_ofNat]
      exact (Nat.mod_eq_of_lt hn).symm
  have h224 : ∀ x : U8, (x = 224#u8) ↔ x.val = 0xE0 := fun x => hv x 224 (by decide)
  have h237 : ∀ x : U8, (x = 237#u8) ↔ x.val = 0xED := fun x => hv x 237 (by decide)
  have h240 : ∀ x : U8, (x = 240#u8) ↔ x.val = 0xF0 := fun x => hv x 240 (by decide)
  have h244 : ∀ x : U8, (x = 244#u8) ↔ x.val = 0xF4 := fun x => hv x 244 (by decide)
  have hlead : ∀ a : U8, a.val = 0xE0 ∨ a.val = 0xED ∨ a.val = 0xF0 ∨ a.val = 0xF4 ∨
      (a.val ≠ 0xE0 ∧ a.val ≠ 0xED ∧ a.val ≠ 0xF0 ∧ a.val ≠ 0xF4) := by intro a; omega
  match l, h, hr with
  | [], h, hr =>
    simp only [List.length_nil] at h
    omega
  | [a], h, hr =>
    simp only [byteAt, List.length_cons, List.length_nil, List.getD_cons_zero] at h hr
    rw [Bool.eq_iff_iff]
    simp [Enc.legal, utf8_islegal, Enc.badLead, byteAt]
    omega
  | [a, b], h, hr =>
    simp only [byteAt, List.length_cons, List.length_nil, List.getD_cons_zero] at h hr
    rw [Bool.eq_iff_iff]
    simp only [Enc.legal, utf8_islegal, Enc.badLead, byteAt, Enc.second, h224, h237, h240, h244]
    rcases hlead a with c | c | c | c | ⟨c1, c2, c3, c4⟩ <;>
      [simp [c]; simp [c]; simp [c]; simp [c]; simp [c1, c2, c3, c4]] <;> omega
  | [a, b, c], h, hr =>
    simp only [byteAt, List.length_cons, List.length_nil, List.getD_cons_zero] at h hr
    rw [Bool.eq_iff_iff]
    simp only [Enc.legal, utf8_islegal, Enc.badLead, byteAt, Enc.second, h224, h237, h240, h244]
    rcases hlead a with c | c | c | c | ⟨c1, c2, c3, c4⟩ <;>
      [simp [c]; simp [c]; simp [c]; simp [c]; simp [c1, c2, c3, c4]] <;> omega
  | [a, b, c, d], h, hr =>
    simp only [byteAt, List.length_cons, List.length_nil, List.getD_cons_zero] at h hr
    rw [Bool.eq_iff_iff]
    simp only [Enc.legal, utf8_islegal, Enc.badLead, byteAt, Enc.second, h224, h237, h240, h244]
    rcases hlead a with c | c | c | c | ⟨c1, c2, c3, c4⟩ <;>
      [simp [c]; simp [c]; simp [c]; simp [c]; simp [c1, c2, c3, c4]] <;> omega
  | a :: b :: c :: d :: e :: l, h, hr =>
    simp only [List.length_cons] at h
    omega

/-! ### `utf8_verifystr` and `verify_literal` -/

/-- `s.get(i..e)`, inside the slice. -/
theorem Enc.get_range (s : Slice U8) (i e : Usize) (h1 : i.val ≤ e.val) (h2 : e.val ≤ s.val.length) :
    ∃ t, core.slice.Slice.get (core.slice.index.SliceIndexRangeUsizeSlice U8) s
      { start := i, «end» := e } = ok (some t) ∧ t.val = slice s.val i.val e.val := by
  simp only [core.slice.Slice.get, core.slice.index.SliceIndexRangeUsizeSlice.get]
  rw [ite_eq_left (show i ≤ e ∧ e.val ≤ s.length from ⟨by scalar_tac, h2⟩)]
  refine ⟨_, rfl, ?_⟩
  simp [slice, List.slice]

/-- `s.get(i..e)`, past its end. -/
theorem Enc.get_range_none (s : Slice U8) (i e : Usize) (h2 : s.val.length < e.val) :
    core.slice.Slice.get (core.slice.index.SliceIndexRangeUsizeSlice U8) s
      { start := i, «end» := e } = ok none := by
  simp only [core.slice.Slice.get, core.slice.index.SliceIndexRangeUsizeSlice.get]
  rw [ite_eq_right (show ¬ (i ≤ e ∧ e.val ≤ s.length) from fun h => by
    have := h.2; simp only [Slice.length] at this; omega)]

theorem Enc.verifystr_none {s : List U8} (h : utf8_verifychar s = none) : utf8_verifystr s = 0 := by
  rw [utf8_verifystr]; split
  · rfl
  · next h' => rw [h] at h'; cases h'

theorem Enc.verifystr_some {s : List U8} {l : Nat} (h : utf8_verifychar s = some l) :
    utf8_verifystr s = l + utf8_verifystr (s.drop l) := by
  rw [utf8_verifystr]; split
  · next h' => rw [h] at h'; cases h'
  · next l' h' => rw [h] at h'; cases h'; rfl

theorem Enc.verifychar_le {s : List U8} {l : Nat} (h : utf8_verifychar s = some l) :
    0 < l ∧ l ≤ s.length := by
  unfold utf8_verifychar at h
  split at h
  · cases h
  · next lead tl =>
    have := utf_mblen_pos lead
    simp only at h
    split_ifs at h
    simp only [Option.some.injEq] at h
    omega

theorem Enc.verifystr_le (s : List U8) : utf8_verifystr s ≤ s.length := by
  induction hn : s.length using Nat.strong_induction_on generalizing s with
  | _ n ih =>
    cases h : utf8_verifychar s with
    | none => rw [Enc.verifystr_none h]; omega
    | some l =>
      have := Enc.verifychar_le h
      have := ih (s.drop l).length (by simp only [List.length_drop]; omega) (s.drop l) rfl
      rw [Enc.verifystr_some h]
      simp only [List.length_drop] at this
      omega

/-- The character at `i`. -/
theorem Enc.verifychar_drop {s : List U8} {i : Nat} (h : i < s.length) :
    utf8_verifychar (s.drop i) =
      if byteAt s i = 0#u8 then none
      else if i + utf_mblen (byteAt s i) ≤ s.length ∧
          utf8_islegal (slice s i (i + utf_mblen (byteAt s i))) = true then
        some (utf_mblen (byteAt s i)) else none := by
  rw [drop_eq_cons h]
  unfold utf8_verifychar
  simp only
  rw [← drop_eq_cons h]
  have h0 : ((byteAt s i).val = 0) ↔ (byteAt s i = 0#u8) := val_eq (b := 0#u8)
  simp only [h0, slice, Nat.add_sub_cancel_left, List.length_drop]
  split
  · rfl
  · have : (utf_mblen (byteAt s i) ≤ s.length - i) ↔ (i + utf_mblen (byteAt s i) ≤ s.length) := by omega
    simp only [this]

theorem Enc.ascii_iff (b : U8) : (b &&& 128#u8 = 0#u8) ↔ b.val < 0x80 := by
  revert b; each_byte

/-- A byte below 0x80, other than NUL, is a character. -/
theorem Enc.verifychar_ascii {s : List U8} {i : Nat} (h : i < s.length) (h0 : byteAt s i ≠ 0#u8)
    (h1 : (byteAt s i).val < 0x80) : utf8_verifychar (s.drop i) = some 1 := by
  have hl : utf_mblen (byteAt s i) = 1 := by unfold utf_mblen; rw [ite_eq_left h1]
  rw [Enc.verifychar_drop h, ite_eq_right h0, hl, slice_cons (by omega) (by omega),
    slice_nil (Nat.le_refl _)]
  simp [utf8_islegal, h1]
  omega

/-- `utf8_verifystr`'s loop. On a platform of 32 bits, `i + l` needs the room
that `hs` leaves: the model bounds a slice by `usize::MAX`, Rust by
`isize::MAX`. -/
theorem Enc.verifystr_loop_spec (i : Usize) (s : Slice U8) (hs : s.val.length + 4 < 2 ^ 32)
    (hi : i.val ≤ s.val.length) :
    encoding.utf8_verifystr_loop i s ⦃ r => r.val = i.val + utf8_verifystr (s.val.drop i.val) ⦄ := by
  have hmax : 2 ^ 32 - 1 ≤ Usize.max := by scalar_tac
  unfold encoding.utf8_verifystr_loop
  rw [get_eq, bind_ok]
  by_cases hlt : i.val < s.val.length
  · rw [getElem?_eq_byteAt hlt]
    simp only [lift_eq, bind_ok]
    split
    · next h1 =>
      have h1 := (Enc.ascii_iff _).1 h1
      split
      · next h0 =>
        refine (WP.spec_ok _).2 ?_
        rw [Enc.verifystr_none (by rw [Enc.verifychar_drop hlt, ite_eq_left h0])]
        rfl
      · next h0 =>
        step as ⟨i2, hi2⟩
        refine WP.spec_mono (Enc.verifystr_loop_spec i2 s hs (by omega)) ?_
        intro r hr
        rw [hr, hi2, Enc.verifystr_some (Enc.verifychar_ascii hlt h0 h1), List.drop_drop]
        omega
    · next h1 =>
      have h1 : ¬ (byteAt s.val i.val).val < 0x80 := fun h => h1 ((Enc.ascii_iff _).2 h)
      have h0 : byteAt s.val i.val ≠ 0#u8 := by
        intro h; rw [h] at h1; exact h1 (by decide)
      obtain ⟨l, hl, hlv⟩ := ok_of_spec (utf8_mblen_spec (byteAt s.val i.val))
      rw [hl, bind_ok]
      have hpos := utf_mblen_pos (byteAt s.val i.val)
      have hle4 : utf_mblen (byteAt s.val i.val) ≤ 4 := by
        rcases Enc.mblen_range (byteAt s.val i.val) with h | h | h | h <;> omega
      step as ⟨i2, hi2⟩
      by_cases hin : i2.val ≤ s.val.length
      · obtain ⟨t, ht, htv⟩ := Enc.get_range s i i2 (by omega) hin
        rw [ht, bind_ok]
        simp only
        have htl : t.val.length = utf_mblen (byteAt s.val i.val) := by
          rw [htv, slice_length hin]; omega
        have hb0 : byteAt t.val 0 = byteAt s.val i.val := by
          have := slice_getElem? (l := s.val) (i := i.val) (e := i2.val) (k := 0) (by omega) hin
          rw [← htv, getElem?_eq_byteAt (by omega)] at this
          simpa using this
        rw [Enc.islegal_eq t (by omega) (by omega), bind_ok,
          Enc.legal_eq t.val (by rw [htl, hb0])]
        have hc := Enc.verifychar_drop hlt
        rw [ite_eq_right h0, ← hlv, ← hi2, ← htv] at hc
        split
        · next hleg =>
          rw [ite_eq_left ⟨hin, hleg⟩] at hc
          refine WP.spec_mono (Enc.verifystr_loop_spec i2 s hs hin) ?_
          intro r hr
          rw [hr, Enc.verifystr_some hc, List.drop_drop, hi2]
          omega
        · next hleg =>
          rw [ite_eq_right (fun h => hleg h.2)] at hc
          refine (WP.spec_ok _).2 ?_
          rw [Enc.verifystr_none hc]
          rfl
      · rw [Enc.get_range_none s i i2 (by omega), bind_ok]
        refine (WP.spec_ok _).2 ?_
        rw [Enc.verifystr_none]
        · rfl
        · rw [Enc.verifychar_drop hlt, ite_eq_right h0, ite_eq_right (fun h => hin (by omega))]
  · rw [List.getElem?_eq_none (by omega)]
    refine (WP.spec_ok _).2 ?_
    rw [List.drop_eq_nil_of_le (by omega), Enc.verifystr_none rfl]
    rfl
termination_by s.val.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `encoding::verify_literal`. `hs` leaves room for the length of the last
character (`Enc.verifystr_loop_spec`). -/
theorem verify_literal_spec (s : Slice U8) (hs : s.val.length + 4 < 2 ^ 32) :
    encoding.verify_literal s ⦃ r => r =
      if utf8_verifystr s.val = s.val.length then .Ok ()
      else .Err (Diag.invalidByteSequence (s.val.drop (utf8_verifystr s.val))) ⦄ := by
  unfold encoding.verify_literal encoding.utf8_verifystr
  obtain ⟨r, hr, hrv⟩ := ok_of_spec (Enc.verifystr_loop_spec 0#usize s hs (by simp))
  have hrv : r.val = utf8_verifystr s.val := by
    rw [hrv]; show 0 + utf8_verifystr (s.val.drop 0) = _; rw [List.drop_zero, Nat.zero_add]
  have hle := Enc.verifystr_le s.val
  rw [hr, bind_ok]
  simp only [core.slice.Slice.get, core.slice.index.SliceIndexRangeFromUsizeSlice.get]
  rw [ite_eq_left (show r.val ≤ s.length by simp only [Slice.length]; omega), bind_ok]
  simp only [core.slice.Slice.is_empty, bind_ok]
  have hdrop : (s.drop r).val = s.val.drop r.val := by simp [Slice.drop]
  have hlen : (s.drop r).length = s.val.length - r.val := by
    simp only [Slice.length, hdrop, List.length_drop]
  rw [hlen]
  by_cases hall : utf8_verifystr s.val = s.val.length
  · rw [ite_eq_left (by simp; omega), ite_eq_left hall]
    exact (WP.spec_ok _).2 rfl
  · rw [ite_eq_right (by simp; omega), ite_eq_right hall]
    simp only [encoding.invalid_byte_sequence, bind_ok, hdrop, hrv]
    exact (WP.spec_ok _).2 rfl

/-! ### `mbcliplen` -/

theorem Enc.mbcliplen_nil (limit : Nat) : mbcliplen [] limit = 0 := by rw [mbcliplen]

theorem Enc.mbcliplen_drop {s : List U8} {i : Nat} (h : i < s.length) (limit : Nat) :
    mbcliplen (s.drop i) limit =
      if byteAt s i = 0#u8 ∨ limit < utf_mblen (byteAt s i) then 0
      else if limit = utf_mblen (byteAt s i) then utf_mblen (byteAt s i)
      else utf_mblen (byteAt s i) +
        mbcliplen (s.drop (i + utf_mblen (byteAt s i))) (limit - utf_mblen (byteAt s i)) := by
  have h0 : ((byteAt s i).val = 0) ↔ (byteAt s i = 0#u8) := val_eq (b := 0#u8)
  rw [drop_eq_cons h, mbcliplen]
  simp only [h0]
  rw [← drop_eq_cons h, List.drop_drop]

/-- It takes at most `limit` bytes. -/
theorem Enc.mbcliplen_le (s : List U8) (limit : Nat) : mbcliplen s limit ≤ limit := by
  induction hn : limit using Nat.strong_induction_on generalizing s limit with
  | _ n ih =>
    subst hn
    match s with
    | [] => rw [mbcliplen]; omega
    | lead :: tl =>
      have := utf_mblen_pos lead
      rw [mbcliplen]
      split
      · omega
      split
      · omega
      · next h1 h2 =>
        have := ih (limit - utf_mblen lead) (by omega) ((lead :: tl).drop (utf_mblen lead))
          (limit - utf_mblen lead) rfl
        omega

/-- `mbcliplen`'s loop. `hl` leaves room for `clen + l`, as `hs` does in
`Enc.verifystr_loop_spec`. -/
theorem Enc.mbcliplen_loop_spec (clen : Usize) (s : Slice U8) (limit : Usize)
    (hl : limit.val + 4 < 2 ^ 32) (hc : clen.val ≤ limit.val) :
    encoding.mbcliplen_loop clen s limit
      ⦃ r => r.val = clen.val + mbcliplen (s.val.drop clen.val) (limit.val - clen.val) ⦄ := by
  have hmax : 2 ^ 32 - 1 ≤ Usize.max := by scalar_tac
  unfold encoding.mbcliplen_loop
  rw [get_eq, bind_ok]
  by_cases hlt : clen.val < s.val.length
  · rw [getElem?_eq_byteAt hlt]
    have hm := Enc.mbcliplen_drop hlt (limit.val - clen.val)
    simp only
    split
    · next h0 =>
      refine (WP.spec_ok _).2 ?_
      rw [hm, ite_eq_left (Or.inl h0)]
      rfl
    · next h0 =>
      obtain ⟨l, hl', hlv⟩ := ok_of_spec (utf8_mblen_spec (byteAt s.val clen.val))
      rw [hl', bind_ok]
      have hpos := utf_mblen_pos (byteAt s.val clen.val)
      have hle4 : utf_mblen (byteAt s.val clen.val) ≤ 4 := by
        rcases Enc.mblen_range (byteAt s.val clen.val) with h | h | h | h <;> omega
      step as ⟨i, hi⟩
      split
      · next h1 =>
        have h1 : limit.val < i.val := by scalar_tac
        refine (WP.spec_ok _).2 ?_
        rw [hm, ite_eq_left (Or.inr (by omega))]
        rfl
      · next h1 =>
        have h1 : ¬ limit.val < i.val := by scalar_tac
        rw [ite_eq_right (by rintro (h | h); exact h0 h; omega)] at hm
        split
        · next h2 =>
          have h2 : i.val = limit.val := by rw [h2]
          refine (WP.spec_ok _).2 ?_
          rw [hm, ite_eq_left (by omega)]
          omega
        · next h2 =>
          have h2 : ¬ i.val = limit.val := fun h => h2 (UScalar.eq_of_val_eq h)
          rw [ite_eq_right (by omega)] at hm
          refine WP.spec_mono (Enc.mbcliplen_loop_spec i s limit hl (by omega)) ?_
          intro r hr
          rw [hr, hm, hi, hlv, Nat.sub_add_eq]
          omega
  · rw [List.getElem?_eq_none (by omega)]
    refine (WP.spec_ok _).2 ?_
    rw [List.drop_eq_nil_of_le (by omega), Enc.mbcliplen_nil]
    rfl
termination_by limit.val - clen.val
decreasing_by scalar_decr_tac

/-- `encoding::mbcliplen`. In valid UTF-8 the length that the C returns is
never past the end; the Rust code cuts it there. -/
theorem mbcliplen_spec (s : Slice U8) (limit : Usize) (_hs : s.val.length < 2 ^ 32)
    (hl : limit.val + 4 < 2 ^ 32) :
    encoding.mbcliplen s limit ⦃ r => r.val = min (mbcliplen s.val limit.val) s.val.length ⦄ := by
  unfold encoding.mbcliplen
  obtain ⟨r, hr, hrv⟩ := ok_of_spec (Enc.mbcliplen_loop_spec 0#usize s limit hl (by simp))
  have hrv : r.val = mbcliplen s.val limit.val := by
    rw [hrv]; show 0 + mbcliplen (s.val.drop 0) (limit.val - 0) = _
    rw [List.drop_zero, Nat.zero_add, Nat.sub_zero]
  rw [hr, bind_ok]
  refine (WP.spec_ok _).2 ?_
  have hlen : (Slice.len s).val = s.val.length := by simp
  rw [← hrv, ← hlen]
  unfold core.cmp.impls.OrdUsize.min
  split <;> scalar_tac

end ScanL
