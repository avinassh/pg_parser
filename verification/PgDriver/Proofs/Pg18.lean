/-
The accessors of `pg_grammar_tables::pg18::Pg18` read the tables that Bison made of PostgreSQL 18's
gram.y.
-/
import PgDriver.Cert.Pg18
import PgDriver.Proofs.Lookups
open Aeneas Aeneas.Std Result pg_parser
set_option linter.auxLemma false

namespace Driver

theorem get?_some {t : Bison.Table} {i v : Int} (h : t.get? i = some v) :
    0 ≤ i ∧ i < t.size ∧ v = t.entry i.toNat := by
  unfold Bison.Table.get? at h
  split at h
  · next hi => exact ⟨hi.1, hi.2, (Option.some.inj h).symm⟩
  · cases h

theorem entry_range (t : Bison.Table) (i : Nat) :
    -(t.bias : Int) ≤ t.entry i ∧ t.entry i < 2 ^ t.width - (t.bias : Int) := by
  have h : t.digit i < 2 ^ t.width := Nat.mod_lt _ (Nat.two_pow_pos _)
  have h' : (t.digit i : Int) < 2 ^ t.width := by exact_mod_cast h
  unfold Bison.Table.entry
  omega

/-- Read a static with signed elements. -/
theorem signed_get {ty : IScalarTy} {t : Bison.Table} {n : Usize} (h : t.size = n.val)
    (hw : t.width = ty.numBits) (hb : t.bias = 2 ^ (ty.numBits - 1)) {i : Usize} {v : Int}
    (hv : t.get? i.val = some v) :
    ∃ x, Array.index_usize (Tables.signed ty t n h) i = ok x ∧ x.val = v ∧
      -(2 ^ (ty.numBits - 1) : Int) ≤ v ∧ v < 2 ^ (ty.numBits - 1) := by
  obtain ⟨h0, h1, rfl⟩ := get?_some hv
  rw [Int.toNat_natCast]
  have hn : i.val < n.val := by omega
  have hr := entry_range t i.val
  have hpos : 0 < ty.numBits := by cases ty <;> simp
  have hpow : (2 : Int) ^ ty.numBits = 2 * 2 ^ (ty.numBits - 1) := by
    rw [← Int.pow_succ']; congr 1; omega
  rw [hw, hb, hpow] at hr
  push_cast at hr
  obtain ⟨x, hx, hx'⟩ := ok_of_spec (Array.index_usize_spec (Tables.signed ty t n h) i
    (by simpa using hn))
  refine ⟨x, hx, ?_, by omega, by omega⟩
  rw [hx']
  simp only [Tables.signed, Array.from_val, List.getElem_map, List.getElem_range]
  show (BitVec.ofInt ty.numBits (t.entry i.val)).toInt = _
  rw [BitVec.toInt_ofInt]
  exact Int.bmod_eq_of_le (by push_cast; rw [hpow]; omega) (by push_cast; rw [hpow]; omega)

theorem unsigned_get {ty : UScalarTy} {t : Bison.Table} {n : Usize} (h : t.size = n.val)
    (hw : t.width = ty.numBits) (hb : t.bias = 0) {i : Usize} {v : Int}
    (hv : t.get? i.val = some v) :
    ∃ x, Array.index_usize (Tables.unsigned ty t n h) i = ok x ∧ (x.val : Int) = v := by
  obtain ⟨h0, h1, rfl⟩ := get?_some hv
  rw [Int.toNat_natCast]
  have hn : i.val < n.val := by omega
  have hr := entry_range t i.val
  rw [hw, hb] at hr
  obtain ⟨x, hx, hx'⟩ := ok_of_spec (Array.index_usize_spec (Tables.unsigned ty t n h) i
    (by simpa using hn))
  refine ⟨x, hx, ?_⟩
  rw [hx']
  simp only [Tables.unsigned, Array.from_val, List.getElem_map, List.getElem_range]
  show ((BitVec.ofInt ty.numBits (t.entry i.val)).toNat : Int) = _
  rw [BitVec.toNat_ofInt]
  push_cast
  rw [Int.toNat_of_nonneg (Int.emod_nonneg _ (by positivity)),
    Int.emod_eq_of_lt (by omega) (by omega)]

theorem index_some {α : Type} {n : Usize} {a : Array α n} {i : Usize} {x : α}
    (h : Array.index_usize a i = ok x) : a.val[i.val]? = some x := by
  unfold Array.index_usize at h
  split at h
  · simp at h
  · next y hy =>
    obtain rfl : y = x := by simpa using h
    exact hy

theorem usize_from (x : U16) : (core.convert.num.FromUsizeU16.from x).val = x.val := by scalar_tac

theorem i32_from (x : I16) : (core.convert.num.FromI32I16.from x).val = x.val := by scalar_tac

open pg_parser.pg_grammar_tables.pg18 in
/-- PostgreSQL 18's grammar. -/
theorem reads : Reads Pg18.Insts.Pg_grammar_tablesGrammarGrammar _root_.Pg18.tables where
  YYFINAL := ⟨931#u16, by
    show ok Pg18.Insts.Pg_grammar_tablesGrammarGrammar.YYFINAL = _
    rw [Pg18.Insts.Pg_grammar_tablesGrammarGrammar.YYFINAL], rfl⟩
  YYLAST := ⟨123831#i32, by
    show ok Pg18.Insts.Pg_grammar_tablesGrammarGrammar.YYLAST = _
    rw [Pg18.Insts.Pg_grammar_tablesGrammarGrammar.YYLAST], rfl⟩
  YYNTOKENS := ⟨542#u16, by
    show ok Pg18.Insts.Pg_grammar_tablesGrammarGrammar.YYNTOKENS = _
    rw [Pg18.Insts.Pg_grammar_tablesGrammarGrammar.YYNTOKENS], rfl⟩
  YYPACT_NINF := ⟨(-5941)#i32, by
    show ok Pg18.Insts.Pg_grammar_tablesGrammarGrammar.YYPACT_NINF = _
    rw [Pg18.Insts.Pg_grammar_tablesGrammarGrammar.YYPACT_NINF], rfl⟩
  YYTABLE_NINF := ⟨(-3012)#i32, by
    show ok Pg18.Insts.Pg_grammar_tablesGrammarGrammar.YYTABLE_NINF = _
    rw [Pg18.Insts.Pg_grammar_tablesGrammarGrammar.YYTABLE_NINF], rfl⟩
  translate := by
    intro code kind h
    unfold Yacc.YYTOKEN Yacc.YYTRANSLATE at h
    have hi := usize_from code
    show ∃ x, Pg18.Insts.Pg_grammar_tablesGrammarGrammar.translate code = _ ∧ _
    unfold Pg18.Insts.Pg_grammar_tablesGrammarGrammar.translate tables.YYTRANSLATE
    simp only [bind_ok, lift_eq, get_eq]
    by_cases hc : code.val < 780
    · -- `yytranslate[0]` is 0, so C's test for the end of the input changes nothing.
      have hk : _root_.Pg18.YYTRANSLATE.get? code.val = some kind := by
        split at h
        · next h0 =>
          rw [show (code.val : Int) = 0 by omega, ← h]
          decide +kernel
        · rwa [ite_eq_left ⟨by omega, by show (code.val : Int) ≤ 779; omega⟩] at h
      obtain ⟨x, hx, hx'⟩ := unsigned_get (ty := .U16) (t := _root_.Pg18.YYTRANSLATE)
        (n := 780#usize) rfl rfl rfl (i := core.convert.num.FromUsizeU16.from code)
        (by rw [hi]; exact hk)
      rw [Array.to_slice, Slice.from_val, index_some hx]
      exact ⟨x, rfl, hx'⟩
    · rw [ite_eq_right (by omega), ite_eq_right (by
        rintro ⟨_, h⟩; have h : (code.val : Int) ≤ 779 := h; omega)] at h
      obtain rfl := Option.some.inj h
      rw [Array.to_slice, Slice.from_val, List.getElem?_eq_none (by
        rw [Array.property, hi]; show 780 ≤ _; omega)]
      refine ⟨_, rfl, ?_⟩
      rw [Pg18.Insts.Pg_grammar_tablesGrammarGrammar.YYUNDEF_KIND]
      rfl
  pact := by
    intro state v hv
    obtain ⟨x, hx, hx', _, _⟩ := signed_get (ty := .I32) (t := _root_.Pg18.YYPACT) (n := 6502#usize)
      rfl rfl rfl (i := core.convert.num.FromUsizeU16.from state) (by rw [usize_from]; exact hv)
    refine ⟨x, ?_, hx', ?_⟩
    · show Pg18.Insts.Pg_grammar_tablesGrammarGrammar.pact state = _
      unfold Pg18.Insts.Pg_grammar_tablesGrammarGrammar.pact tables.YYPACT
      rw [bind_ok, lift_eq, bind_ok]
      exact hx
    · rcases _root_.Pg18.Cert.checked.yypact_le hv with rfl | h
      · decide
      · exact h
  defact := by
    intro state v hv
    obtain ⟨x, hx, hx'⟩ := unsigned_get (ty := .U16) (t := _root_.Pg18.YYDEFACT) (n := 6502#usize)
      rfl rfl rfl (i := core.convert.num.FromUsizeU16.from state) (by rw [usize_from]; exact hv)
    refine ⟨x, ?_, hx'⟩
    show Pg18.Insts.Pg_grammar_tablesGrammarGrammar.defact state = _
    unfold Pg18.Insts.Pg_grammar_tablesGrammarGrammar.defact tables.YYDEFACT
    rw [bind_ok, lift_eq, bind_ok, hx, bind_ok]
    rfl
  pgoto := by
    intro nterm v hv
    obtain ⟨x, hx, hx', _, h⟩ := signed_get (ty := .I16) (t := _root_.Pg18.YYPGOTO) (n := 734#usize)
      rfl rfl rfl (i := core.convert.num.FromUsizeU16.from nterm) (by rw [usize_from]; exact hv)
    refine ⟨core.convert.num.FromI32I16.from x, ?_, by rw [i32_from]; exact hx', ?_⟩
    · show Pg18.Insts.Pg_grammar_tablesGrammarGrammar.pgoto nterm = _
      unfold Pg18.Insts.Pg_grammar_tablesGrammarGrammar.pgoto tables.YYPGOTO
      rw [bind_ok, lift_eq, bind_ok, hx, bind_ok]
    · have : v < 32768 := h
      omega
  defgoto := by
    intro nterm v hv
    obtain ⟨x, hx, hx'⟩ := unsigned_get (ty := .U16) (t := _root_.Pg18.YYDEFGOTO) (n := 734#usize)
      rfl rfl rfl (i := core.convert.num.FromUsizeU16.from nterm) (by rw [usize_from]; exact hv)
    refine ⟨x, ?_, hx'⟩
    show Pg18.Insts.Pg_grammar_tablesGrammarGrammar.defgoto nterm = _
    unfold Pg18.Insts.Pg_grammar_tablesGrammarGrammar.defgoto tables.YYDEFGOTO
    rw [bind_ok, lift_eq, bind_ok, hx, bind_ok]
    rfl
  table := by
    intro i v hv
    obtain ⟨x, hx, hx', h1, h2⟩ := signed_get (ty := .I16) (t := _root_.Pg18.YYTABLE)
      (n := 123832#usize) rfl rfl rfl hv
    refine ⟨core.convert.num.FromI32I16.from x, ?_, by rw [i32_from]; exact hx', ?_, ?_⟩
    · show Pg18.Insts.Pg_grammar_tablesGrammarGrammar.table i = _
      unfold Pg18.Insts.Pg_grammar_tablesGrammarGrammar.table tables.YYTABLE
      rw [bind_ok, hx, bind_ok]
    · exact h1
    · have : v < 32768 := h2
      omega
  check := by
    intro i v hv
    obtain ⟨x, hx, hx', _, _⟩ := signed_get (ty := .I16) (t := _root_.Pg18.YYCHECK)
      (n := 123832#usize) rfl rfl rfl hv
    refine ⟨core.convert.num.FromI32I16.from x, ?_, by rw [i32_from]; exact hx'⟩
    show Pg18.Insts.Pg_grammar_tablesGrammarGrammar.check i = _
    unfold Pg18.Insts.Pg_grammar_tablesGrammarGrammar.check tables.YYCHECK
    rw [bind_ok, hx, bind_ok]
  r1 := by
    intro rule v hv
    obtain ⟨x, hx, hx'⟩ := unsigned_get (ty := .U16) (t := _root_.Pg18.YYR1) (n := 3436#usize)
      rfl rfl rfl (i := core.convert.num.FromUsizeU16.from rule) (by rw [usize_from]; exact hv)
    refine ⟨x, ?_, hx'⟩
    show Pg18.Insts.Pg_grammar_tablesGrammarGrammar.r1 rule = _
    unfold Pg18.Insts.Pg_grammar_tablesGrammarGrammar.r1 tables.YYR1
    rw [bind_ok, lift_eq, bind_ok, hx, bind_ok]
    rfl
  r2 := by
    intro rule v hv
    obtain ⟨x, hx, hx'⟩ := unsigned_get (ty := .U8) (t := _root_.Pg18.YYR2) (n := 3436#usize)
      rfl rfl rfl (i := core.convert.num.FromUsizeU16.from rule) (by rw [usize_from]; exact hv)
    refine ⟨x, ?_, hx'⟩
    show Pg18.Insts.Pg_grammar_tablesGrammarGrammar.r2 rule = _
    unfold Pg18.Insts.Pg_grammar_tablesGrammarGrammar.r2 tables.YYR2
    rw [bind_ok, lift_eq, bind_ok]
    exact hx

end Driver
