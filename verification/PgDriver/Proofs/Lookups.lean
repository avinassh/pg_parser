/-
The port's lookups in the tables of the grammar are those of `yyparse`, wherever C defines them.
-/
import PgLexer.Proofs.Base
import PgDriver.Code.Funs
import PgDriver.Spec.Yyparse
open Aeneas Aeneas.Std Result pg_parser
set_option linter.auxLemma false

namespace Driver

/-- The accessors of the grammar `g` read the tables `T`, and the entries fit in the port's types. -/
structure Reads {G : Type} (g : pg_grammar_tables.grammar.Grammar G) (T : Yacc.Tables) : Prop where
  YYFINAL : ∃ x, g.YYFINAL = ok x ∧ (x.val : Int) = T.YYFINAL
  YYLAST : ∃ x, g.YYLAST = ok x ∧ x.val = T.YYLAST
  YYNTOKENS : ∃ x, g.YYNTOKENS = ok x ∧ (x.val : Int) = T.YYNTOKENS
  YYPACT_NINF : ∃ x, g.YYPACT_NINF = ok x ∧ x.val = T.YYPACT_NINF
  YYTABLE_NINF : ∃ x, g.YYTABLE_NINF = ok x ∧ x.val = T.YYTABLE_NINF
  /-- `YYTRANSLATE`. The port has no test for the end of the input, whose entry is 0. -/
  translate : ∀ (code : U16) (kind : Int), Yacc.YYTOKEN T code.val = some kind →
    ∃ x, g.translate code = ok x ∧ (x.val : Int) = kind
  pact : ∀ (state : U16) (v : Int), T.yypact.get? state.val = some v →
    ∃ x, g.pact state = ok x ∧ x.val = v ∧ v ≤ 2147418112
  defact : ∀ (state : U16) (v : Int), T.yydefact.get? state.val = some v →
    ∃ x, g.defact state = ok x ∧ (x.val : Int) = v
  pgoto : ∀ (nterm : U16) (v : Int), T.yypgoto.get? nterm.val = some v →
    ∃ x, g.pgoto nterm = ok x ∧ x.val = v ∧ v ≤ 32767
  defgoto : ∀ (nterm : U16) (v : Int), T.yydefgoto.get? nterm.val = some v →
    ∃ x, g.defgoto nterm = ok x ∧ (x.val : Int) = v
  table : ∀ (i : Usize) (v : Int), T.yytable.get? i.val = some v →
    ∃ x, g.table i = ok x ∧ x.val = v ∧ -32768 ≤ v ∧ v ≤ 32767
  check : ∀ (i : Usize) (v : Int), T.yycheck.get? i.val = some v → ∃ x, g.check i = ok x ∧ x.val = v
  r1 : ∀ (rule : U16) (v : Int), T.yyr1.get? rule.val = some v →
    ∃ x, g.r1 rule = ok x ∧ (x.val : Int) = v
  r2 : ∀ (rule : U16) (v : Int), T.yyr2.get? rule.val = some v →
    ∃ x, g.r2 rule = ok x ∧ (x.val : Int) = v

/-- The port's names for what `yyparse` does next. -/
def ActionOf (a : Int) (ninf : Int) : driver.Action → Prop
  | .Shift next => 0 < a ∧ (next.val : Int) = a
  | .Reduce rule => a ≤ 0 ∧ a ≠ ninf ∧ (rule.val : Int) = -a
  | .Error => a ≤ 0 ∧ a = ninf

theorem entry_cases {T : Yacc.Tables} {i x : Int} {e : Option Int} (h : Yacc.entry T i x = some e) :
    (¬ (0 ≤ i ∧ i ≤ T.YYLAST) ∧ e = none) ∨ ((0 ≤ i ∧ i ≤ T.YYLAST) ∧
      ∃ c, T.yycheck.get? i = some c ∧
        (c ≠ x ∧ e = none ∨ c = x ∧ ∃ a, T.yytable.get? i = some a ∧ e = some a)) := by
  unfold Yacc.entry at h
  by_cases hi : 0 ≤ i ∧ i ≤ T.YYLAST
  · rw [ite_eq_left hi] at h
    refine .inr ⟨hi, ?_⟩
    simp only [Option.bind_eq_bind, Option.bind_eq_some_iff] at h
    obtain ⟨c, hc, h⟩ := h
    refine ⟨c, hc, ?_⟩
    by_cases hx : c = x
    · rw [ite_eq_left hx] at h
      simp only [Option.bind_eq_some_iff, Option.some.injEq] at h
      obtain ⟨a, ha, h⟩ := h
      exact .inr ⟨hx, a, ha, h.symm⟩
    · rw [ite_eq_right hx] at h
      exact .inl ⟨hx, (Option.some.inj h).symm⟩
  · rw [ite_eq_right hi] at h
    exact .inl ⟨hi, (Option.some.inj h).symm⟩

/-! Casts that lose nothing. -/

theorem hcast_i32 (x : U16) : (UScalar.hcast .I32 x : I32).val = x.val := by
  have h : x.val ≤ IScalar.max .I32 := by
    have := x.hBounds
    simp only [IScalar.max] at *; scalar_tac
  simpa using UScalar.hcast_inBounds_spec .I32 x h

theorem hcast_usize {i : I32} (h : 0 ≤ i.val) :
    ((IScalar.hcast .Usize i : Usize).val : Int) = i.val := by
  have h' : i.val ≤ UScalar.max .Usize := by scalar_tac
  simpa using IScalar.hcast_inBounds_spec .Usize i ⟨h, h'⟩

theorem hcast_u16 {i : I32} (h : 0 ≤ i.val) (h' : i.val ≤ 65535) :
    ((IScalar.hcast .U16 i : U16).val : Int) = i.val := by
  have h' : i.val ≤ UScalar.max .U16 := by
    rwa [show ((UScalar.max .U16 : Nat) : Int) = 65535 by simp; scalar_tac]
  simpa using IScalar.hcast_inBounds_spec .U16 i ⟨h, h'⟩

theorem neg_eq {i : I32} (h : -32768 ≤ i.val) : ∃ x : I32, -. i = ok x ∧ x.val = -i.val :=
  ok_of_spec (IScalar.neg_step i (by scalar_tac))

section
variable {G : Type} {g : pg_grammar_tables.grammar.Grammar G} {T : Yacc.Tables} (h : Reads g T)
include h

theorem default_action_eq {state : U16} {v : Int} (hv : T.yydefact.get? state.val = some v) :
    ∃ rule : U16, (rule.val : Int) = v ∧
      driver.default_action g state = ok (if v = 0 then .Error else .Reduce rule) := by
  obtain ⟨x, h1, h2⟩ := h.defact _ _ hv
  refine ⟨x, h2, ?_⟩
  unfold driver.default_action
  rw [h1, bind_ok]
  split
  · rw [ite_eq_left (by rw [← h2]; rfl)]
  · next hne =>
    rw [ite_eq_right]
    intro h0
    exact hne (UScalar.eq_of_val_eq (by show x.val = 0; omega))

theorem table_action_eq {state kind : U16} {pact : I32} {e : Option Int} (hp : pact.val ≤ 2147418112)
    (he : Yacc.entry T (pact.val + (kind.val : Int)) kind.val = some e) :
    match e with
    | none => driver.table_action g state pact kind = driver.default_action g state
    | some a => ∃ action, driver.table_action g state pact kind = ok action ∧
        ActionOf a T.YYTABLE_NINF action := by
  obtain ⟨last, hlast, hlast'⟩ := h.YYLAST
  have hk := hcast_i32 kind
  unfold driver.table_action I32.Insts.CoreConvertFromU16.from
  rw [bind_ok]
  obtain ⟨i, hi, hi'⟩ := ok_of_spec (I32.add_spec (x := pact) (y := UScalar.hcast .I32 kind)
    (by scalar_tac) (by scalar_tac))
  rw [hi, bind_ok]
  rw [hk] at hi'
  rw [← hi'] at he
  have h0 : (0#i32 ≤ i) ↔ 0 ≤ i.val := by scalar_tac
  have h1 : (i ≤ last) ↔ i.val ≤ T.YYLAST := by rw [← hlast']; scalar_tac
  rcases entry_cases he with ⟨hn, rfl⟩ | ⟨⟨hge, hle⟩, c, hc, he⟩
  · dsimp only
    split
    · next hge =>
      rw [hlast, bind_ok, ite_eq_right]
      exact fun hle => hn ⟨h0.mp hge, h1.mp hle⟩
    · rfl
  · rw [ite_eq_left (h0.mpr hge), hlast, bind_ok, ite_eq_left (h1.mpr hle)]
    have hu := hcast_usize hge
    obtain ⟨x, hx, hx'⟩ := h.check (IScalar.hcast .Usize i) c (by rw [hu]; exact hc)
    simp only [lift_eq, bind_ok, hx]
    have hxk : x = UScalar.hcast .I32 kind ↔ c = (kind.val : Int) := by
      rw [← hk, ← hx']; exact ⟨fun h => by rw [h], fun h => IScalar.eq_of_val_eq h⟩
    rcases he with ⟨hne, rfl⟩ | ⟨rfl, a, ha, rfl⟩
    · rw [ite_eq_right (fun h => hne (hxk.mp h))]
    · obtain ⟨y, hy, rfl, _, _⟩ := h.table (IScalar.hcast .Usize i) a (by rw [hu]; exact ha)
      obtain ⟨ninf, hninf, hninf'⟩ := h.YYTABLE_NINF
      rw [ite_eq_left (hxk.mpr rfl), hy, bind_ok, hninf]
      by_cases hpos : 0 < y.val
      · rw [ite_eq_left (show y > 0#i32 by scalar_tac)]
        exact ⟨_, rfl, hpos, hcast_u16 (by omega) (by omega)⟩
      · rw [ite_eq_right (show ¬ y > 0#i32 by scalar_tac), bind_ok]
        by_cases hN : y = ninf
        · rw [ite_eq_left hN]
          exact ⟨_, rfl, by omega, by rw [← hninf', hN]⟩
        · rw [ite_eq_right hN]
          obtain ⟨z, hz, hz'⟩ := neg_eq (i := y) (by omega)
          rw [hz, bind_ok]
          refine ⟨_, rfl, by omega, fun h => hN (IScalar.eq_of_val_eq (by rw [h, hninf'])), ?_⟩
          rw [hcast_u16 (by omega) (by omega), hz']

theorem goto_eq {rule below : U16} {v : Int} (hv : Yacc.goto T rule.val below.val = some v) :
    ∃ x, driver.goto g rule below = ok x ∧ (0 ≤ v → (x.val : Int) = v) := by
  unfold Yacc.goto at hv
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff] at hv
  obtain ⟨lhs, h1, p, h2, e, he, hv⟩ := hv
  obtain ⟨x1, hx1, rfl⟩ := h.r1 _ _ h1
  obtain ⟨nt, hnt, hnt'⟩ := h.YYNTOKENS
  obtain ⟨last, hlast, hlast'⟩ := h.YYLAST
  rw [← hnt'] at h2 hv
  have hge : nt.val ≤ x1.val := by
    unfold Bison.Table.get? at h2
    split at h2
    · omega
    · cases h2
  unfold driver.goto I32.Insts.CoreConvertFromU16.from
  rw [hx1, bind_ok, hnt, bind_ok]
  obtain ⟨n, hn, hn'⟩ := ok_of_spec (U16.sub_spec (x := x1) (y := nt) hge)
  have hn' : (n.val : Int) = x1.val - nt.val := by scalar_tac
  rw [← hn'] at h2 hv
  obtain ⟨q, hq, rfl, hq'⟩ := h.pgoto n _ h2
  have hb := hcast_i32 below
  rw [hn, bind_ok, hq, bind_ok, bind_ok]
  obtain ⟨i, hi, hi'⟩ := ok_of_spec (I32.add_spec (x := q) (y := UScalar.hcast .I32 below)
    (by scalar_tac) (by scalar_tac))
  rw [hi, bind_ok]
  rw [hb] at hi'
  rw [← hi'] at he
  have h0 : (0#i32 ≤ i) ↔ 0 ≤ i.val := by scalar_tac
  have h1 : (i ≤ last) ↔ i.val ≤ T.YYLAST := by rw [← hlast']; scalar_tac
  -- Every way to `yydefgoto`.
  have hdef : e = none → ∃ x, g.defgoto n = ok x ∧ (0 ≤ v → (x.val : Int) = v) := by
    rintro rfl
    obtain ⟨x, hx, hx'⟩ := h.defgoto n v hv
    exact ⟨x, hx, fun _ => hx'⟩
  rcases entry_cases he with ⟨hne, he⟩ | ⟨⟨hge, hle⟩, c, hc, he⟩
  · by_cases hge : 0 ≤ i.val
    · rw [ite_eq_left (h0.mpr hge), hlast, bind_ok,
        ite_eq_right (fun hle => hne ⟨hge, h1.mp hle⟩)]
      exact hdef he
    · rw [ite_eq_right (fun h => hge (h0.mp h))]
      exact hdef he
  · rw [ite_eq_left (h0.mpr hge), hlast, bind_ok, ite_eq_left (h1.mpr hle)]
    have hu := hcast_usize hge
    obtain ⟨x, hx, hx'⟩ := h.check (IScalar.hcast .Usize i) c (by rw [hu]; exact hc)
    simp only [lift_eq, bind_ok, hx]
    have hxk : x = UScalar.hcast .I32 below ↔ c = (below.val : Int) := by
      rw [← hb, ← hx']; exact ⟨fun h => by rw [h], fun h => IScalar.eq_of_val_eq h⟩
    rcases he with ⟨hne, he⟩ | ⟨rfl, a, ha, rfl⟩
    · rw [ite_eq_right (fun h => hne (hxk.mp h))]
      exact hdef he
    · obtain ⟨y, hy, rfl, _, _⟩ := h.table (IScalar.hcast .Usize i) a (by rw [hu]; exact ha)
      obtain rfl : y.val = v := Option.some.inj hv
      rw [ite_eq_left (hxk.mpr rfl), hy, bind_ok]
      exact ⟨_, rfl, fun h => hcast_u16 h (by omega)⟩

end

/-- gram.y's `YYLLOC_DEFAULT`. -/
theorem default_location_loop_eq (rhs : Slice I32) (i : Usize) :
    ∃ x, driver.default_location_loop rhs i = ok x ∧
      x.val = Yacc.YYLLOC_DEFAULT ((rhs.val.drop i.val).map (·.val)) := by
  rw [driver.default_location_loop.eq_def]
  dsimp only
  by_cases hi : i.val < rhs.val.length
  · rw [ite_eq_left (show i < Slice.len rhs by scalar_tac)]
    obtain ⟨x, hx, hx'⟩ := ok_of_spec (Slice.index_usize_spec rhs i hi)
    rw [hx, bind_ok, List.drop_eq_getElem_cons hi, ← hx']
    by_cases h0 : 0 ≤ x.val
    · rw [ite_eq_left (show x ≥ 0#i32 by scalar_tac)]
      exact ⟨x, rfl, by simp [Yacc.YYLLOC_DEFAULT, h0]⟩
    · rw [ite_eq_right (show ¬ x ≥ 0#i32 by scalar_tac)]
      obtain ⟨j, hj, hj'⟩ := ok_of_spec (Usize.add_spec (x := i) (y := 1#usize) (by scalar_tac))
      obtain ⟨y, hy, hy'⟩ := default_location_loop_eq rhs j
      rw [hj, bind_ok]
      refine ⟨y, hy, ?_⟩
      rw [hy', show j.val = i.val + 1 from hj']
      simp [Yacc.YYLLOC_DEFAULT, h0]
  · rw [ite_eq_right (show ¬ i < Slice.len rhs by scalar_tac)]
    refine ⟨_, rfl, ?_⟩
    rw [List.drop_eq_nil_of_le (by omega)]
    rfl
termination_by rhs.val.length - i.val
decreasing_by scalar_decr_tac

theorem default_location_eq (rhs : Slice I32) :
    ∃ x, driver.default_location rhs = ok x ∧
      x.val = Yacc.YYLLOC_DEFAULT (rhs.val.map (·.val)) :=
  default_location_loop_eq rhs 0#usize

end Driver
