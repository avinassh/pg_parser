/-
The port's `parse` is `yyparse`: its loop, and the stacks that grow around it.

Growth differs from C's, and does not show: the port starts with 64 entries (or with the size that an
earlier parse left), C with 200, and each doubles its own until it has `YYMAXDEPTH`.
-/
import PgDriver.Proofs.Loop
import PgLexer.Proofs.NextToken
open Aeneas Aeneas.Std Result pg_parser
set_option linter.auxLemma false

namespace Driver

/-! ### The storage -/

/-- The slices that `Stacks::slices` gives. -/
def storage (S : driver.Stacks) : Bool → Slice U16 × Slice slot.Slot × Slice I32
  | true => (S.states.slice, S.values.slice, S.locs.slice)
  | false => (S.first.states.to_slice, S.first.values.to_slice, S.first.locs.to_slice)

/-- The storage after a loan of its slices, which end as `t`. -/
def restore (S : driver.Stacks) (spilled : Bool) (t : Slice U16 × Slice slot.Slot × Slice I32) :
    driver.Stacks :=
  match spilled with
  | true => { S with states := ⟨t.1⟩, values := ⟨t.2.1⟩, locs := ⟨t.2.2⟩ }
  | false => { S with first := ⟨S.first.states.from_slice t.1, S.first.values.from_slice t.2.1,
      S.first.locs.from_slice t.2.2⟩ }

theorem slices_eq (S : driver.Stacks) (spilled : Bool) :
    driver.Stacks.slices S spilled = ok (storage S spilled, restore S spilled) := by
  cases spilled <;>
    simp only [driver.Stacks.slices, lift_eq, bind_ok, uncurry_apply_pair, Bool.false_eq_true,
      ite_true, ite_false, alloc.vec.Vec.deref_mut, Array.to_slice_mut] <;> rfl

/-- The three slices have `n` rows. -/
def Rows (n : Nat) (t : Slice U16 × Slice slot.Slot × Slice I32) : Prop :=
  t.1.val.length = n ∧ t.2.1.val.length = n ∧ t.2.2.val.length = n

theorem storage_restore {S : driver.Stacks} {spilled : Bool}
    {t : Slice U16 × Slice slot.Slot × Slice I32} {n : Nat} (h : Rows n (storage S spilled))
    (ht : Rows n t) : storage (restore S spilled t) spilled = t := by
  obtain ⟨s, v, l⟩ := t
  obtain ⟨h1, h2, h3⟩ := ht
  cases spilled with
  | true => rfl
  | false =>
    have hn : n = 64 := by
      rw [← h.1]
      show (S.first.states.to_slice).val.length = 64
      simp [Array.to_slice]
    subst hn
    simp only [storage, restore, Array.to_slice]
    congr 1
    · exact Slice.ext _ _ (by rw [Slice.from_val, Array.from_slice_val _ _ h1])
    congr 1
    · exact Slice.ext _ _ (by rw [Slice.from_val, Array.from_slice_val _ _ h2])
    · exact Slice.ext _ _ (by rw [Slice.from_val, Array.from_slice_val _ _ h3])

theorem resize_val {α : Type} {inst : core.clone.Clone α} {v : alloc.vec.Vec α} {n : Usize} {x : α}
    (hx : inst.clone x = ok x) (h : v.val.length ≤ n.val) :
    ∃ v', alloc.vec.Vec.resize inst v n x = ok v' ∧
      v'.val = v.val ++ List.replicate (n.val - v.val.length) x := by
  obtain ⟨v', hv, hv'⟩ := ok_of_spec (alloc.vec.Vec.resize_spec inst v n x hx)
  refine ⟨v', hv, ?_⟩
  rw [hv', List.resize, ite_eq_left (Nat.zero_le _), List.take_of_length_le h]

/-- The storage `t` with more rows at its end. -/
def Extends (t t' : Slice U16 × Slice slot.Slot × Slice I32) : Prop :=
  (∃ e, t'.1.val = t.1.val ++ e) ∧ (∃ e, t'.2.1.val = t.2.1.val ++ e) ∧
    ∃ e, t'.2.2.val = t.2.2.val ++ e

/-- `Stacks::resize`, on vectors that become no shorter. -/
theorem resize_eq {S : driver.Stacks} {n : Usize} (h1 : S.states.val.length ≤ n.val)
    (h2 : S.values.val.length ≤ n.val) (h3 : S.locs.val.length ≤ n.val) :
    ∃ S', driver.Stacks.resize S n = ok S' ∧ Rows n.val (storage S' true) ∧
      Extends (storage S true) (storage S' true) := by
  obtain ⟨v1, hv1, hv1'⟩ := resize_val (inst := core.clone.CloneU16) (x := 0#u16) rfl h1
  obtain ⟨v2, hv2, hv2'⟩ := resize_val (inst := slot.Slot.Insts.CoreCloneClone)
    (x := slot.Slot.UNSET) rfl h2
  obtain ⟨v3, hv3, hv3'⟩ := resize_val (inst := core.clone.CloneI32) (x := (-1)#i32) rfl h3
  unfold driver.Stacks.resize
  simp only [hv1, hv2, hv3, bind_ok]
  refine ⟨_, rfl, ⟨?_, ?_, ?_⟩, ⟨_, hv1'⟩, ⟨_, hv2'⟩, ⟨_, hv3'⟩⟩
  · show v1.val.length = _
    rw [hv1', List.length_append, List.length_replicate]; omega
  · show v2.val.length = _
    rw [hv2', List.length_append, List.length_replicate]; omega
  · show v3.val.length = _
    rw [hv3', List.length_append, List.length_replicate]; omega

theorem extend_val {α : Type} {inst : core.clone.Clone α} {n : Usize} (hinst : ∀ x, inst.clone x = ok x)
    (a : Array α n) :
    ∃ v, alloc.vec.Vec.extend_from_slice inst (alloc.vec.Vec.new α) a.to_slice = ok v ∧
      v.val = a.val := by
  have hval : a.to_slice.val = a.val := by simp [Array.to_slice]
  unfold alloc.vec.Vec.extend_from_slice
  obtain ⟨l, hl, hl', _⟩ := ok_of_spec (List.clone_spec (l := a.to_slice.val) fun x _ => hinst x)
  rw [dite_eq_left (by simp; scalar_tac), hl]
  exact ⟨_, bind_tc_ok _ _, by simp [hl', hval]⟩

/-- `Stacks::grow`, on stacks that are full but not at their limit. -/
theorem grow_eq {S : driver.Stacks} {spilled : Bool} {n : Nat} (h : Rows n (storage S spilled))
    (h64 : 64 ≤ n) (hn : n < 10000) :
    ∃ S' n', driver.Stacks.grow S spilled = ok S' ∧ Rows n' (storage S' true) ∧
      Extends (storage S spilled) (storage S' true) ∧ (n + 1 < n' ∨ 10000 ≤ n') := by
  unfold driver.Stacks.grow
  cases spilled with
  | true =>
    have h1 : S.states.val.length = n := h.1
    have h2 : S.values.val.length = n := h.2.1
    have h3 : S.locs.val.length = n := h.2.2
    have hlen : (alloc.vec.Vec.len S.states).val = n := by scalar_tac
    obtain ⟨m, hm, hm'⟩ := ok_of_spec (Usize.mul_spec (x := 2#usize)
      (y := alloc.vec.Vec.len S.states) (by scalar_tac))
    replace hm' : m.val = 2 * n := by rw [hm', hlen]; rfl
    have hmin : (core.cmp.impls.OrdUsize.min m driver.YYMAXDEPTH).val = min (2 * n) 10000 := by
      have hmax : driver.YYMAXDEPTH.val = 10000 := by unfold driver.YYMAXDEPTH; rfl
      unfold core.cmp.impls.OrdUsize.min
      split <;> scalar_tac
    simp only [ite_true, hm, bind_ok, lift_eq]
    obtain ⟨S', hS, hrows, hext⟩ := resize_eq (S := S)
      (n := core.cmp.impls.OrdUsize.min m driver.YYMAXDEPTH) (by omega) (by omega) (by omega)
    exact ⟨S', _, hS, hrows, hext, by omega⟩
  | false =>
    obtain rfl : 64 = n := by rw [← h.1]; simp [storage, Array.to_slice]
    obtain ⟨v1, hv1, hv1'⟩ := extend_val (inst := core.clone.CloneU16) (fun _ => rfl) S.first.states
    obtain ⟨v2, hv2, hv2'⟩ := extend_val (inst := slot.Slot.Insts.CoreCloneClone) (fun _ => rfl)
      S.first.values
    obtain ⟨v3, hv3, hv3'⟩ := extend_val (inst := core.clone.CloneI32) (fun _ => rfl) S.first.locs
    have hsize : 2#usize * driver.FIRST_DEPTH = ok 128#usize := by
      unfold driver.FIRST_DEPTH
      obtain ⟨x, hx, hx'⟩ := ok_of_spec (Usize.mul_spec (x := 2#usize) (y := 64#usize)
        (by scalar_tac))
      rw [hx, show x = 128#usize from UScalar.eq_of_val_eq hx']
    unfold driver.Stacks.spill
    simp only [Bool.false_eq_true, ite_false, alloc.vec.Vec.clear, lift_eq, bind_ok, hv1, hv2, hv3,
      hsize]
    obtain ⟨S', hS, hrows, e1, e2, e3⟩ := resize_eq
      (S := { S with states := v1, values := v2, locs := v3 }) (n := 128#usize)
      (by simp [hv1']) (by simp [hv2']) (by simp [hv3'])
    refine ⟨S', _, hS, hrows, ⟨?_, ?_, ?_⟩, .inl (by simp)⟩
    · obtain ⟨e, he⟩ := e1; exact ⟨e, by rw [he]; simp [storage, Array.to_slice]; exact hv1'⟩
    · obtain ⟨e, he⟩ := e2; exact ⟨e, by rw [he]; simp [storage, Array.to_slice]; exact hv2'⟩
    · obtain ⟨e, he⟩ := e3; exact ⟨e, by rw [he]; simp [storage, Array.to_slice]; exact hv3'⟩

/-! ### The loop with growth -/

theorem rows_append {α : Type} {l e : List α} {n : Nat} (h : n < l.length) :
    rows (l ++ e) n = rows l n := by
  unfold rows
  rw [List.drop_append_of_le_length (by omega), List.take_append_of_le_length (by simp; omega)]

section
variable {G T R σ ν : Type} {g : pg_grammar_tables.grammar.Grammar G} {tables : Yacc.Tables}
  {ts : pg_lexer.TokenSource T} {rd : driver.Reducer R} {c : Yacc.Calls σ ν pg_lexer.diag.PgError}
  {Rel : T → R → pg_lexer.token.Token → List slot.Slot → σ → List ν → Option ν → Int → Prop}
  {End : T → R → σ → Prop}

/-- What a parse has stored stays when its storage grows. -/
theorem Same.extend {v : Vars T R} {st : Yacc.St ν} {s : σ} (h : Same tables Rel v st s) {n : Nat}
    {t : Slice U16 × Slice slot.Slot × Slice I32} (ht : Rows n t)
    (hext : Extends (v.states, v.values, v.locs) t) :
    Same tables Rel { v with states := t.1, values := t.2.1, locs := t.2.2 } st s := by
  obtain ⟨⟨e1, h1⟩, ⟨e2, h2⟩, ⟨e3, h3⟩⟩ := hext
  dsimp only at h1 h2 h3
  have hin := h.inside
  refine { values_len := ht.2.1.trans ht.1.symm, locs_len := ht.2.2.trans ht.1.symm, inside := ?_,
           yystate := h.yystate, yyss := ?_, yyls := ?_, yyvs := h.yyvs, rel := ?_,
           yychar := h.yychar, room := h.room, size := h.size }
  · show v.depth.val < t.1.val.length
    rw [h1, List.length_append]; omega
  · show st.yyss = (t.1.val.take v.depth.val).reverse.map _
    rw [h1, List.take_append_of_le_length (by omega)]; exact h.yyss
  · show st.yyls = (rows t.2.2.val v.depth.val).map _
    rw [h3, rows_append (by rw [h.locs_len]; exact hin)]; exact h.yyls
  · show Rel _ _ _ (rows t.2.1.val v.depth.val) _ _ _ _
    rw [h2, rows_append (by rw [h.values_len]; exact hin)]; exact h.rel

/-- The results of the two are the same. -/
def SameResult : core.result.Result Unit pg_lexer.diag.PgError → Except pg_lexer.diag.PgError Unit → Prop
  | .Ok (), .ok () => True
  | .Err e, .error e' => e = e'
  | _, _ => False

/-- What `parse` does with what its loop returns. -/
def after (g : pg_grammar_tables.grammar.Grammar G) (ts : pg_lexer.TokenSource T)
    (rd : driver.Reducer R) (S : driver.Stacks) (spilled : Bool) :
    core.result.Result driver.Stop pg_lexer.diag.PgError × Slice U16 × Slice slot.Slot × Slice I32 ×
      T × R × pg_lexer.token.Token →
      Result (core.result.Result Unit pg_lexer.diag.PgError × driver.Stacks × T × R)
  | (.Ok .Accepted, states, values, locs, t, r, _) =>
    ok (.Ok (), restore S spilled (states, values, locs), t, r)
  | (.Ok (.Full now), states, values, locs, t, r, last) => do
    let S' ← driver.Stacks.grow (restore S spilled (states, values, locs)) spilled
    driver.parse_loop g ts rd S' t r true now last
  | (.Err e, states, values, locs, t, r, _) =>
    ok (.Err e, restore S spilled (states, values, locs), t, r)

theorem parse_loop_step {S : driver.Stacks} {spilled : Bool} {v : Vars T R}
    (h : storage S spilled = (v.states, v.values, v.locs)) :
    driver.parse_loop g ts rd S v.tokens v.reducer spilled ⟨v.depth, v.state, v.lookahead⟩ v.last =
      (loop g ts rd v >>= after g ts rd S spilled) := by
  rw [driver.parse_loop.eq_def, slices_eq, h]
  simp only [bind_ok, uncurry_apply_pair]
  unfold loop driver.run
  congr 1
  funext ⟨x, states, values, locs, t, r, last⟩
  rcases x with (_ | now) | e <;>
    simp only [uncurry_apply_pair, branch_Ok, branch_Err, from_residual_Err, bind_ok, after]

/-- The port's stacks are full: its loop returns to grow them. -/
theorem loop_full {v : Vars T R} (h : v.depth.val < v.states.val.length)
    (hfull : v.states.val.length ≤ v.depth.val + 1) (hmax : v.states.val.length < 10000) :
    loop g ts rd v = ok (.Ok (.Full ⟨v.depth, v.state, v.lookahead⟩), v.states, v.values, v.locs,
      v.tokens, v.reducer, v.last) := by
  have hlen : (Slice.len v.states).val = v.states.val.length := by scalar_tac
  unfold loop
  rw [driver.run_loop.eq_def]
  simp only [full_eq (show v.depth.val < (Slice.len v.states).val by omega), hlen, bind_ok]
  rw [ite_eq_left (by rw [decide_eq_true_eq]; omega)]

/-- From a state that both share, the port ends as `yyparse` does. -/
theorem loop_eq (hg : Reads g tables) (hi : Implements ts rd c Rel End) :
    ∀ (st : Yacc.St ν) (s : σ) (o : Except pg_lexer.diag.PgError Unit × σ),
      Yacc.run tables c st s = some o →
      ∀ (S : driver.Stacks) (spilled : Bool) (v : Vars T R),
        Rows v.states.val.length (storage S spilled) → 64 ≤ v.states.val.length →
        Same tables Rel v st s →
        ∃ x S' t' r', (loop g ts rd v >>= after g ts rd S spilled) = ok (x, S', t', r') ∧
          SameResult x o.1 ∧ End t' r' o.2 := by
  refine Yacc.run.partial_correctness tables c (fun st s o => ∀ (S : driver.Stacks) (spilled : Bool)
    (v : Vars T R), Rows v.states.val.length (storage S spilled) → 64 ≤ v.states.val.length →
      Same tables Rel v st s →
      ∃ x S' t' r', (loop g ts rd v >>= after g ts rd S spilled) = ok (x, S', t', r') ∧
        SameResult x o.1 ∧ End t' r' o.2) ?_
  intro run' ih st s o h
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff] at h
  obtain ⟨next, hnext, h⟩ := h
  -- With room for the state.
  have hroom : ∀ (S : driver.Stacks) (spilled : Bool) (v : Vars T R),
      Rows v.states.val.length (storage S spilled) → 64 ≤ v.states.val.length →
      Same tables Rel v st s →
      (v.depth.val + 1 < v.states.val.length ∨ 10000 ≤ v.states.val.length) →
      ∃ x S' t' r', (loop g ts rd v >>= after g ts rd S spilled) = ok (x, S', t', r') ∧
        SameResult x o.1 ∧ End t' r' o.2 := by
    intro S spilled v hrows h64 hsame hr
    have hp := pass hg hi hsame hr hnext
    cases next with
    | go st' s' =>
      obtain ⟨v', hloop, hsame', hlen⟩ := hp
      rw [hloop]
      rw [← hlen] at hrows h64
      exact ih st' s' o h S spilled v' hrows h64 hsame'
    | stop result s' =>
      obtain ⟨⟨x, states, values, locs, t, r, last⟩, hloop, _, _, _, hend, hres⟩ := hp
      obtain rfl := Option.some.inj h
      rw [hloop, bind_tc_ok]
      rcases x with (_ | now) | e <;> rcases result with e' | ⟨⟩ <;>
        first
        | exact hres.elim
        | exact ⟨_, _, _, _, rfl, hres, hend⟩
  intro S spilled v hrows h64 hsame
  by_cases hr : v.depth.val + 1 < v.states.val.length ∨ 10000 ≤ v.states.val.length
  · exact hroom S spilled v hrows h64 hsame hr
  · -- Grow, and go on.
    rw [loop_full hsame.inside (by omega) (by omega), bind_tc_ok]
    have ht : Rows v.states.val.length (v.states, v.values, v.locs) :=
      ⟨rfl, hsame.values_len, hsame.locs_len⟩
    have hst := storage_restore hrows ht
    obtain ⟨S', n', hgrow, hrows', hext, hr'⟩ := grow_eq
      (S := restore S spilled (v.states, v.values, v.locs)) (spilled := spilled)
      (n := v.states.val.length) (by rw [hst]; exact ht) h64 (by omega)
    rw [hst] at hext
    have hsame' := hsame.extend hrows' hext
    unfold after
    dsimp only
    rw [hgrow, bind_ok, parse_loop_step (v := { v with
      states := (storage S' true).1, values := (storage S' true).2.1, locs := (storage S' true).2.2 })
      rfl]
    have hn : (storage S' true).1.val.length = n' := hrows'.1
    have hle : v.states.val.length ≤ n' := by
      obtain ⟨⟨e, he⟩, _⟩ := hext
      dsimp only at he
      rw [← hn, he, List.length_append]; omega
    have hin := hsame.inside
    exact hroom S' true _ (by rw [hn]; exact hrows')
      (by show 64 ≤ (storage S' true).1.val.length; omega) hsame'
      (by show v.depth.val + 1 < (storage S' true).1.val.length ∨
            10000 ≤ (storage S' true).1.val.length
          omega)

theorem resize_rows (S : driver.Stacks) (n : Usize) :
    ∃ S', driver.Stacks.resize S n = ok S' ∧ Rows n.val (storage S' true) := by
  obtain ⟨v1, hv1, hv1'⟩ := ok_of_spec (alloc.vec.Vec.resize_spec core.clone.CloneU16 S.states n
    0#u16 rfl)
  obtain ⟨v2, hv2, hv2'⟩ := ok_of_spec (alloc.vec.Vec.resize_spec slot.Slot.Insts.CoreCloneClone
    S.values n slot.Slot.UNSET rfl)
  obtain ⟨v3, hv3, hv3'⟩ := ok_of_spec (alloc.vec.Vec.resize_spec core.clone.CloneI32 S.locs n
    (-1)#i32 rfl)
  unfold driver.Stacks.resize
  simp only [hv1, hv2, hv3, bind_ok]
  refine ⟨_, rfl, ?_, ?_, ?_⟩
  · show v1.val.length = _
    rw [hv1', List.resize_length]
  · show v2.val.length = _
    rw [hv2', List.resize_length]
  · show v3.val.length = _
    rw [hv3', List.resize_length]

/-- `Stacks::start` gives the three stacks one size. -/
theorem start_eq (S : driver.Stacks) : ∃ spilled S' n, driver.Stacks.start S = ok (spilled, S') ∧
    64 ≤ n ∧ Rows n (storage S' spilled) := by
  have h64 : driver.FIRST_DEPTH.val = 64 := by unfold driver.FIRST_DEPTH; rfl
  have h1 : (alloc.vec.Vec.len S.states).val = S.states.val.length := by scalar_tac
  have h2 : (alloc.vec.Vec.len S.values).val = S.values.val.length := by scalar_tac
  have h3 : (alloc.vec.Vec.len S.locs).val = S.locs.val.length := by scalar_tac
  obtain ⟨S', hS, hrows⟩ := resize_rows S (alloc.vec.Vec.len S.states)
  unfold driver.Stacks.start
  dsimp only
  split
  · next hgt =>
    have hgt' : 64 < S.states.val.length := by scalar_tac
    have hdec : decide (alloc.vec.Vec.len S.states > driver.FIRST_DEPTH) = true :=
      decide_eq_true hgt
    simp only [hS, bind_ok, hdec]
    split
    · exact ⟨true, S', _, rfl, by omega, hrows⟩
    next hv =>
    split
    · exact ⟨true, S', _, rfl, by omega, hrows⟩
    next hl =>
    refine ⟨true, S, S.states.val.length, rfl, by omega, rfl, ?_, ?_⟩
    · show S.values.val.length = _
      simpa using hv
    · show S.locs.val.length = _
      simpa using hl
  · next hgt =>
    have hdec : decide (alloc.vec.Vec.len S.states > driver.FIRST_DEPTH) = false :=
      decide_eq_false hgt
    rw [hdec]
    exact ⟨false, S, 64, rfl, by omega, by simp [storage, Array.to_slice], by
      simp [storage, Array.to_slice], by simp [storage, Array.to_slice]⟩

/-- The token before the first one, for an error at the start. -/
def noToken : pg_lexer.token.Token :=
  { code := 0#u16, start := 0#u32, «end» := 0#u32, value := .None }

/-- `parse` is `yyparse`, for a source that is not too long. -/
theorem parse_eq (hg : Reads g tables) (hi : Implements ts rd c Rel End) {S : driver.Stacks} {t : T}
    {r : R} {s : σ} {src : Str} {o : Except pg_lexer.diag.PgError Unit × σ}
    (hsrc : ts.source t = ok src) (hlen : (Slice.len src).val ≤ 2 ^ 30 - 3)
    (hrel : Rel t r noToken [] s [] none 0) (h : Yacc.yyparse tables c s = some o) :
    ∃ x S' t' r', driver.parse g ts rd S t r = ok (x, S', t', r') ∧ SameResult x o.1 ∧
      End t' r' o.2 := by
  obtain ⟨m, hmax, hm⟩ := ScanL.max_input_len
  obtain ⟨spilled, S', n, hstart, h64, hrows⟩ := start_eq S
  let v : Vars T R := ⟨(storage S' spilled).1, (storage S' spilled).2.1, (storage S' spilled).2.2,
    t, r, noToken, 0#usize, 0#u16, none⟩
  have hn : v.states.val.length = n := hrows.1
  have hsame : Same tables Rel v { yystacksize := Yacc.YYINITDEPTH } s := by
    refine { values_len := hrows.2.1.trans hrows.1.symm, locs_len := hrows.2.2.trans hrows.1.symm,
             inside := ?_, yystate := fun _ => rfl, yyss := ?_, yyls := ?_, yyvs := rfl,
             rel := ?_, yychar := trivial, room := ?_, size := ?_ }
    · show 0 < v.states.val.length
      omega
    · show [] = (v.states.val.take 0).reverse.map _
      simp
    · show [] = (rows v.locs.val 0).map _
      simp [rows]
    · show Rel t r noToken (rows v.values.val 0) s [] none 0
      rw [show rows v.values.val 0 = [] by simp [rows]]; exact hrel
    · show 0 < 200
      omega
    · show 200 ≤ 10000
      omega
  obtain ⟨x, S'', t', r', heq, hres, hend⟩ := loop_eq hg hi _ _ _ h S' spilled v
    (by rw [hn]; exact hrows) (by omega) hsame
  refine ⟨x, S'', t', r', ?_, hres, hend⟩
  unfold driver.parse core.str.Str.len
  rw [hsrc, bind_ok, bind_ok, hmax, bind_ok, ite_eq_right (by scalar_tac), hstart, bind_ok, uncurry_apply_pair]
  exact (parse_loop_step (v := v) rfl).trans heq

end

end Driver
