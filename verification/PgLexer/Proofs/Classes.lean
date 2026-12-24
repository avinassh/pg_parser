/-
`classes.rs`: the table of character classes says what scan.l's classes say.

Each predicate of the scanner is the test of one of scan.l's definitions
(`is_ident_cont` is `{ident_cont}`), for every byte.
-/
import PgLexer.Proofs.Base
open Aeneas Aeneas.Std Result pg_lexer Flex

namespace Classes

/-- The flags that `classes::flags` gives a byte. -/
def flags (c : U8) : U8 :=
  let f (b : Bool) (n : Nat) : BitVec 8 := if b then BitVec.ofNat 8 n else 0#8
  ⟨f (ScanL.space.has c) 1 ||| f (ScanL.newline.has c) 2 ||| f (ScanL.ident_start.has c) 4 |||
    f (ScanL.ident_cont.has c) 8 ||| f (ScanL.dolq_cont.has c) 16 ||| f (ScanL.self.has c) 32 |||
    f (ScanL.op_chars.has c) 64⟩

theorem SPACE_eq : classes.SPACE = ok 1#u8 := by unfold classes.SPACE; rfl
theorem NEWLINE_eq : classes.NEWLINE = ok 2#u8 := by unfold classes.NEWLINE; rfl
theorem IDENT_START_eq : classes.IDENT_START = ok 4#u8 := by unfold classes.IDENT_START; rfl
theorem IDENT_CONT_eq : classes.IDENT_CONT = ok 8#u8 := by unfold classes.IDENT_CONT; rfl
theorem DOLQ_CONT_eq : classes.DOLQ_CONT = ok 16#u8 := by unfold classes.DOLQ_CONT; rfl
theorem SELF_eq : classes.SELF = ok 32#u8 := by unfold classes.SELF; rfl
theorem OP_CHAR_eq : classes.OP_CHAR = ok 64#u8 := by unfold classes.OP_CHAR; rfl

set_option linter.auxLemma false
set_option linter.style.longLine false

theorem flags_match_1 (c : U8) :
    classes.flags.match_1 (fun _ => Result Bool) c
      (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok false) =
    ok (classes.flags.match_1 (fun _ => Bool) c
      (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => false)) := by
  split <;> rfl
theorem flags_match_4 (c : U8) :
    classes.flags.match_4 (fun _ => Result Bool) c
      (fun _ => ok true) (fun _ => ok true) (fun _ => ok false) =
    ok (classes.flags.match_4 (fun _ => Bool) c
      (fun _ => true) (fun _ => true) (fun _ => false)) := by
  split <;> rfl
theorem flags_match_9 (c : U8) :
    classes.flags.match_9 (fun _ => Result Bool) c
      (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok false) =
    ok (classes.flags.match_9 (fun _ => Bool) c
      (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => false)) := by
  split <;> rfl
theorem flags_match_11 (c : U8) :
    classes.flags.match_11 (fun _ => Result Bool) c
      (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok true) (fun _ => ok false) =
    ok (classes.flags.match_11 (fun _ => Bool) c
      (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => true) (fun _ => false)) := by
  split <;> rfl

/-- `classes::flags` -/
@[simp] theorem flags_eq (c : U8) : classes.flags c = ok (flags c) := by
  delta classes.flags core.num.U8.is_ascii_alphabetic core.num.U8.is_ascii_digit
  simp only [SPACE_eq, NEWLINE_eq, IDENT_START_eq, IDENT_CONT_eq, DOLQ_CONT_eq, SELF_eq, OP_CHAR_eq,
    flags_match_1, flags_match_4, flags_match_9, flags_match_11, ok_ite, bind_ok, lift_eq, ok.injEq]
  revert c; apply forall_u8; decide +kernel

theorem build_loop_spec (t : Std.Array U8 256#usize) (b : Usize) (hb : b.val ≤ 256)
    (ht : ∀ i, i < b.val → t.val[i]? = some (flags ⟨BitVec.ofNat 8 i⟩)) :
    classes.build_loop t b ⦃ r => ∀ i, i < 256 → r.val[i]? = some (flags ⟨BitVec.ofNat 8 i⟩) ⦄ := by
  unfold classes.build_loop
  split
  · simp only [flags_eq, lift_eq]
    step as ⟨t1, ht1⟩
    step as ⟨b1, hb1⟩
    apply build_loop_spec t1 b1 (by scalar_tac)
    intro i hi
    rw [ht1]
    by_cases h : i = b.val
    · subst h
      have : b.val < t.val.length := by scalar_tac
      simp only [Array.set_val_eq, List.getElem?_set_self this]
      congr 2
      apply UScalar.eq_of_val_eq
      rw [UScalar.cast_val_eq]
      show b.val % 2 ^ 8 = (BitVec.ofNat 8 b.val).toNat
      rw [BitVec.toNat_ofNat]
    · simp only [Array.set_val_eq]
      rw [List.getElem?_set_ne (Ne.symm h)]
      exact ht i (by scalar_tac)
  · simp only [WP.spec_ok]
    intro i hi
    exact ht i (by scalar_tac)
termination_by 256 - b.val
decreasing_by scalar_decr_tac

/-- The table holds the flags of every byte. -/
theorem CLASS_eq : ∃ t, classes.CLASS = ok t ∧
    ∀ i, i < 256 → t.val[i]? = some (flags ⟨BitVec.ofNat 8 i⟩) := by
  unfold classes.CLASS classes.build
  exact ok_of_spec (build_loop_spec _ _ (by scalar_tac) (by intro i hi; scalar_tac))

theorem ofNat_val (b : U8) : (⟨BitVec.ofNat 8 b.val⟩ : U8) = b := by
  obtain ⟨b⟩ := b; congr 1; apply BitVec.eq_of_toNat_eq; simp [UScalar.val]

/-- `classes::has` -/
theorem has_eq (b flag : U8) : classes.has b flag = ok (flags b &&& flag != 0#u8) := by
  obtain ⟨t, ht, hf⟩ := CLASS_eq
  unfold classes.has
  rw [ht]
  have h := hf b.val (by scalar_tac)
  rw [ofNat_val] at h
  simp [core.slice.Slice.get, core.slice.index.Usize.get, copied_eq, core.option.Option.unwrap_or, h]

theorem is_space_eq (b : U8) : classes.is_space b = ok (ScanL.space.has b) := by
  simp only [classes.is_space, SPACE_eq, bind_ok, has_eq, ok.injEq]
  revert b; apply forall_u8; decide +kernel

theorem is_newline_eq (b : U8) : classes.is_newline b = ok (ScanL.newline.has b) := by
  simp only [classes.is_newline, NEWLINE_eq, bind_ok, has_eq, ok.injEq]
  revert b; apply forall_u8; decide +kernel

theorem is_non_newline_space_eq (b : U8) :
    classes.is_non_newline_space b = ok (ScanL.non_newline_space.has b) := by
  simp only [classes.is_non_newline_space, SPACE_eq, NEWLINE_eq, bind_ok, has_eq, ok_ite, ok.injEq]
  revert b; apply forall_u8; decide +kernel

theorem is_ident_start_eq (b : U8) :
    classes.is_ident_start b = ok (ScanL.ident_start.has b) := by
  simp only [classes.is_ident_start, IDENT_START_eq, bind_ok, has_eq, ok.injEq]
  revert b; apply forall_u8; decide +kernel

theorem is_ident_cont_eq (b : U8) : classes.is_ident_cont b = ok (ScanL.ident_cont.has b) := by
  simp only [classes.is_ident_cont, IDENT_CONT_eq, bind_ok, has_eq, ok.injEq]
  revert b; apply forall_u8; decide +kernel

theorem is_dolq_start_eq (b : U8) : classes.is_dolq_start b = ok (ScanL.dolq_start.has b) := by
  simp only [classes.is_dolq_start, IDENT_START_eq, bind_ok, has_eq, ok.injEq]
  revert b; apply forall_u8; decide +kernel

theorem is_dolq_cont_eq (b : U8) : classes.is_dolq_cont b = ok (ScanL.dolq_cont.has b) := by
  simp only [classes.is_dolq_cont, DOLQ_CONT_eq, bind_ok, has_eq, ok.injEq]
  revert b; apply forall_u8; decide +kernel

theorem is_self_eq (b : U8) : classes.is_self b = ok (ScanL.self.has b) := by
  simp only [classes.is_self, SELF_eq, bind_ok, has_eq, ok.injEq]
  revert b; apply forall_u8; decide +kernel

theorem is_op_char_eq (b : U8) : classes.is_op_char b = ok (ScanL.op_chars.has b) := by
  simp only [classes.is_op_char, OP_CHAR_eq, bind_ok, has_eq, ok.injEq]
  revert b; apply forall_u8; decide +kernel

/-! ### The standard library's classes of ASCII -/

theorem is_ascii_digit_eq (b : U8) :
    core.num.U8.is_ascii_digit b = ok (ScanL.decdigit.has b) := by
  simp only [core.num.U8.is_ascii_digit, ok_ite, ok.injEq]
  revert b; apply forall_u8; decide +kernel

theorem is_ascii_hexdigit_eq (b : U8) :
    core.num.U8.is_ascii_hexdigit b = ok (ScanL.hexdigit.has b) := by
  simp only [core.num.U8.is_ascii_hexdigit, ok_ite, bind_ok, ok.injEq]
  revert b; apply forall_u8; decide +kernel

end Classes
