/-
`keywords::lookup_entry` is `ScanKeywordLookup` over kwlist.h (`Kwlist.lookup`).
-/
import PgKeywords.Proofs.Table
open Aeneas Aeneas.Std Result pg_keywords
set_option linter.auxLemma false

namespace PgKeywords

theorem lift_ok {α} (x : α) : (lift x : Result α) = ok x := rfl

/-! ### The hash function -/

theorem hash_loop_spec (s : Slice U8) (i : Nat) (a b : U32) (hi : i ≤ s.val.length) :
    keywords.generated.scan_keywords_hash_func_loop ⟨s, i⟩ a b ⦃ (a', b') =>
      (a'.val, b'.val) = ((s.val.drop i).map (·.val)).foldl turn (a.val, b.val) ⦄ := by
  rw [keywords.generated.scan_keywords_hash_func_loop.eq_def]
  unfold core.slice.iter.IteratorSliceIter.next
  by_cases h : i < s.val.length
  · have h' : i < s.len.val := h
    rw [dite_eq_left h', bind_ok]
    simp only [uncurry_apply_pair, lift_ok, bind_ok]
    refine WP.spec_mono (hash_loop_spec s (i + 1) _ _ h) ?_
    rintro ⟨a', b'⟩ h2
    refine Eq.trans h2 ?_
    rw [List.drop_eq_getElem_cons h, List.map_cons, List.foldl_cons]
    congr 1
    simp only [turn, core.num.U32.wrapping_add_val_eq, core.num.U32.wrapping_mul_val_eq,
      mult1, mult2, core.convert.num.FromU32U8.from_val_eq, UScalar.val_or]
    have hsize : UScalar.size .U32 = 2 ^ 32 := by simp [U32.size_eq]
    rw [hsize, Nat.mod_add_mod, Nat.mod_add_mod]
    rfl
  · have h' : ¬ i < s.len.val := h
    rw [dite_eq_right h', bind_ok, List.drop_eq_nil_of_le (by omega)]
    exact (WP.spec_ok _).2 rfl
termination_by s.val.length - i

theorem get_eq {T : Type} (s : Slice T) (i : Usize) :
    core.slice.Slice.get (core.slice.index.SliceIndexUsizeSlice T) s i = ok s.val[i.val]? := by
  simp [core.slice.Slice.get, core.slice.index.Usize.get]

theorem map_or_some (x : I16) (d : I32) :
    core.option.Option.map_or
      keywords.generated.scan_keywords_hash_func.closure.closure.Insts.CoreOpsFunctionFnOnceTupleShared1I16I32
      (some x) d () = ok (core.convert.num.FromI32I16.from x) := by
  simp only [core.option.Option.map_or,
    keywords.generated.scan_keywords_hash_func.closure.closure.Insts.CoreOpsFunctionFnOnceTupleShared1I16I32.call_once,
    bind_ok, uncurry_apply_pair, ite_true]

/-- The closure that reads the hash table: two of its answers fit in an `i32`. -/
theorem slot_spec (a : U32) :
    keywords.generated.scan_keywords_hash_func.closure.Insts.CoreOpsFunctionFnTupleU32I32.call () a
      ⦃ r => r.val = slot a.val ∧ -2 ^ 15 ≤ r.val ∧ r.val < 2 ^ 15 ⦄ := by
  unfold keywords.generated.scan_keywords_hash_func.closure.Insts.CoreOpsFunctionFnTupleU32I32.call
  simp only [lift_ok, bind_ok]
  step as ⟨i, hi⟩
  have hi1 : (UScalar.cast UScalarTy.Usize i).val = a.val % 989 := by
    rw [UScalar.cast_val_eq, hi]
    exact Nat.mod_eq_of_lt (by scalar_tac)
  have hlen : (Array.to_slice keywords.generated.HASH_TABLE).val.length = 989 := by simp
  have hlt : a.val % 989 < (Array.to_slice keywords.generated.HASH_TABLE).val.length := by omega
  rw [get_eq, bind_ok, hi1, List.getElem?_eq_getElem hlt, map_or_some]
  refine (WP.spec_ok _).2 ⟨?_, ?_⟩
  · rw [core.convert.num.FromI32I16.from_val_eq, slot, List.getD_eq_getElem?_getD,
      List.getElem?_map]
    have : (keywords.generated.HASH_TABLE.val)[a.val % 989]? = some
        ((Array.to_slice keywords.generated.HASH_TABLE).val[a.val % 989]) := by
      rw [← List.getElem?_eq_getElem hlt]; simp
    rw [this]; rfl
  · rw [core.convert.num.FromI32I16.from_val_eq]
    scalar_tac

theorem hash_spec (w : Slice U8) :
    keywords.generated.scan_keywords_hash_func w ⦃ r => r.val = hash (w.val.map (·.val)) ⦄ := by
  unfold keywords.generated.scan_keywords_hash_func
    SharedSlice.Insts.CoreIterTraitsCollectIntoIteratorSharedIter.into_iter
  rw [bind_ok]
  refine WP.spec_bind (hash_loop_spec w 0 _ _ (Nat.zero_le _)) ?_
  rintro ⟨a, b⟩ h
  replace h : (a.val, b.val) = _ := h
  rw [seed1, seed2, List.drop_zero] at h
  simp only [uncurry_apply_pair]
  refine WP.spec_bind (slot_spec a) fun i ⟨h1, h2, h3⟩ => ?_
  refine WP.spec_bind (slot_spec b) fun i1 ⟨h4, h5, h6⟩ => ?_
  step as ⟨r, hr⟩
  rw [hr, h1, h4, hash, ← h]

/-! ### What the hash is good for -/

/-- The hash of a word does not depend on the case of its letters. -/
theorem hash_fold (w : List Nat) : hash (w.map Kwlist.fold) = hash w := by
  have h : ∀ (w : List Nat) (x : Nat × Nat), (w.map Kwlist.fold).foldl turn x = w.foldl turn x := by
    intro w
    induction w with
    | nil => intro x; rfl
    | cons b w ih =>
      intro x
      rw [List.map_cons, List.foldl_cons, List.foldl_cons, ih]
      congr 1
      have : Kwlist.fold b ||| 32 = b ||| 32 := by
        unfold Kwlist.fold
        split
        · next hb =>
          have : ∀ b < 91, 65 ≤ b → b + 32 ||| 32 = b ||| 32 := by decide
          exact this b (by omega) hb.1
        · rfl
      rw [turn, turn, this]
  rw [hash, hash, h]

/-- The one entry that can match a word is the one at its hash. -/
theorem lookup_eq (w : List Nat) :
    Kwlist.lookup w = if 0 ≤ hash w then
      (Kwlist.entries[(hash w).toNat]?).bind fun e =>
        if e.1 = w.map Kwlist.fold then some ((hash w).toNat, e) else none
      else none := by
  unfold Kwlist.lookup
  cases hf : Kwlist.entries.zipIdx.find? (fun e => e.1.1 == w.map Kwlist.fold) with
  | some x =>
    obtain ⟨e, i⟩ := x
    have hm := List.mem_of_find?_eq_some hf
    have he : e.1 = w.map Kwlist.fold := by simpa using List.find?_some hf
    have hh : hash w = i := by rw [← hash_fold, ← he]; exact perfect _ hm
    have hg : Kwlist.entries[i]? = some e := by
      have := List.mk_mem_zipIdx_iff_getElem?.1 hm
      simpa using this
    simp [hh, hg, he]
  | none =>
    rw [Option.map_none]
    split
    · cases hg : Kwlist.entries[(hash w).toNat]? with
      | none => rfl
      | some e =>
        have hm : (e, (hash w).toNat) ∈ Kwlist.entries.zipIdx :=
          List.mk_mem_zipIdx_iff_getElem?.2 (by simpa using hg)
        have := List.find?_eq_none.1 hf _ hm
        have hne : e.1 ≠ w.map Kwlist.fold := by simpa using this
        simp [hne]
    · rfl

/-! ### The function -/

/-- The bytes of a row's name: Aeneas models a `str` as its bytes. -/
def nameBytes (k : keywords.Keyword) : Slice U8 := k.name

theorem as_bytes_name (k : keywords.Keyword) :
    core.str.Str.as_bytes k.name = ok (nameBytes k) := rfl

theorem branch_none {T : Type} :
    core.option.Option.Insts.CoreOpsTry_traitTry.branch (none : Option T) = ok (.Break none) := rfl
theorem branch_some {T : Type} (v : T) :
    core.option.Option.Insts.CoreOpsTry_traitTry.branch (some v) = ok (.Continue v) := rfl

theorem try_usize (h : I32) (h0 : 0 ≤ h.val) : ∃ i : Usize, i.val = h.val.toNat ∧
    Usize.Insts.CoreConvertTryFromI32TryFromIntError.try_from h = ok (.Ok i) := by
  refine ⟨⟨BitVec.ofNat _ h.val.toNat⟩, ?_, by
    unfold Usize.Insts.CoreConvertTryFromI32TryFromIntError.try_from; rw [ite_eq_left h0]⟩
  have h2 := h.hBounds
  have h3 : (2 : Nat) ^ 32 ≤ 2 ^ UScalarTy.Usize.numBits :=
    Nat.pow_le_pow_right (by decide) (by have := System.Platform.numBits_eq; simp)
  change (BitVec.ofNat UScalarTy.Usize.numBits h.val.toNat).toNat = _
  rw [BitVec.toNat_ofNat]
  exact Nat.mod_eq_of_lt (by scalar_tac)

theorem try_u16 (h : I32) (h0 : 0 ≤ h.val) (h1 : h.val < 2 ^ 16) : ∃ i : U16, i.val = h.val.toNat ∧
    U16.Insts.CoreConvertTryFromI32TryFromIntError.try_from h = ok (.Ok i) := by
  refine ⟨⟨BitVec.ofNat _ h.val.toNat⟩, ?_, by
    unfold U16.Insts.CoreConvertTryFromI32TryFromIntError.try_from; rw [ite_eq_left ⟨h0, h1⟩]⟩
  exact Nat.mod_eq_of_lt (show h.val.toNat < 2 ^ 16 by omega)

/-- `keywords::lookup_entry`: whatever the word, it ends without a panic, and gives the
keyword and the index that `ScanKeywordLookup` gives. -/
theorem lookup_entry_spec (word : Slice U8) :
    keywords.lookup_entry word ⦃ r =>
      r.map (fun (i, k) => (i.val, row k)) = Kwlist.lookup (word.val.map (·.val)) ⦄ := by
  unfold keywords.lookup_entry
  dsimp only
  split
  · next hlong =>
    refine (WP.spec_ok _).2 ?_
    have hlen : 17 < word.val.length := by
      have := max_len
      have h : keywords.MAX_KEYWORD_LEN.val < word.val.length := hlong
      omega
    cases hl : Kwlist.lookup (word.val.map (·.val)) with
    | none => rfl
    | some x =>
      rw [lookup_eq] at hl
      split at hl
      · obtain ⟨e, h1, h2⟩ := Option.bind_eq_some_iff.1 hl
        split at h2
        · next h3 =>
          have h4 := (names e (List.mem_of_getElem? h1)).1
          rw [h3, List.length_map, List.length_map] at h4
          omega
        · cases h2
      · cases hl
  · refine WP.spec_bind (hash_spec word) fun h hh => ?_
    simp only [lift_ok, bind_ok]
    rw [lookup_eq, ← hh]
    by_cases h0 : 0 ≤ h.val
    · obtain ⟨i, hi, htry⟩ := try_usize h h0
      rw [htry, bind_ok, ite_eq_left h0]
      simp only [core.result.Result.ok, bind_ok, branch_some, get_eq, hi]
      have hrow : Kwlist.entries[h.val.toNat]? =
          ((Array.to_slice keywords.generated.KEYWORDS).val[h.val.toNat]?).map row := by
        rw [← table, List.getElem?_map]; simp
      rw [hrow]
      cases hk : (Array.to_slice keywords.generated.KEYWORDS).val[h.val.toNat]? with
      | none =>
        rw [branch_none, bind_ok]
        exact (WP.spec_ok _).2 rfl
      | some k =>
        rw [hk] at hrow
        obtain ⟨h1, h2⟩ := names (row k) (List.mem_of_getElem? hrow)
        have hlt : h.val.toNat < 494 := by
          rw [← count]; exact (List.getElem?_eq_some_iff.1 hrow).1
        obtain ⟨j, hj, htry⟩ := try_u16 h h0 (by omega)
        rw [branch_some, bind_ok]
        simp only [as_bytes_name, core.slice.ascii.SliceU8.eq_ignore_ascii_case, bind_ok]
        have hname : ((nameBytes k).val.map (·.val)).map Kwlist.fold = (row k).1 := h2
        rw [hname]
        by_cases heq : (row k).1 = (word.val.map (·.val)).map Kwlist.fold
        · have hb : ((word.val.map (·.val)).map Kwlist.fold == (row k).1) = true := by simp [heq]
          rw [hb]
          simp only [ite_true, htry, bind_ok, branch_some]
          refine (WP.spec_ok _).2 ?_
          simp [heq, hj]
        · have hb : ((word.val.map (·.val)).map Kwlist.fold == (row k).1) = false := by
            rw [beq_eq_false_iff_ne]; exact fun h => heq h.symm
          rw [hb, Option.map_some, Option.bind_some, ite_eq_right heq]
          exact (WP.spec_ok _).2 rfl
    · have htry : Usize.Insts.CoreConvertTryFromI32TryFromIntError.try_from h = ok (.Err ()) := by
        unfold Usize.Insts.CoreConvertTryFromI32TryFromIntError.try_from; rw [ite_eq_right h0]
      rw [htry, bind_ok, ite_eq_right h0]
      simp only [core.result.Result.ok, bind_ok, branch_none]
      exact (WP.spec_ok _).2 rfl

end PgKeywords
