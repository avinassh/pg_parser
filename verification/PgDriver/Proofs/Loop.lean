/-
A pass of the port's loop is one of `yyparse`.

The port keeps `yyparse`'s stacks in three slices of one length. Row `depth` of `states` is written
at the start of a pass; `values` and `locs` have the rows from 1 on, as row 0 stands for the
elements beside state 0, which nothing reads.
-/
import PgDriver.Proofs.Lookups
open Aeneas Aeneas.Std Result pg_parser
set_option linter.auxLemma false

namespace Driver

/-! ### Rows of a stack -/

/-- The rows from 1 to `depth`, with the top first. -/
def rows {α : Type} (l : List α) (depth : Nat) : List α := ((l.drop 1).take depth).reverse

section
variable {α : Type} {l : List α} {n k : Nat}

theorem rows_length (h : n < l.length) : (rows l n).length = n := by
  simp [rows]; omega

/-- Write row `n`. -/
theorem rows_set {x : α} (h0 : 0 < n) (h : n < l.length) :
    rows (l.set n x) n = x :: rows l (n - 1) := by
  obtain ⟨n, rfl⟩ : ∃ m, n = m + 1 := ⟨n - 1, by omega⟩
  cases l with
  | nil => simp at h
  | cons a t =>
    simp only [List.length_cons, Nat.add_lt_add_iff_right] at h
    simp only [rows, List.set_cons_succ, List.drop_succ_cons, List.drop_zero, Nat.add_sub_cancel]
    rw [List.take_succ_eq_append_getElem (by simpa using h), List.getElem_set_self,
      List.take_set_of_le (Nat.le_refl _)]
    simp

theorem rows_drop (h : n < l.length) : (rows l n).drop k = rows l (n - k) := by
  unfold rows
  rw [List.drop_reverse, List.take_take, List.length_take, List.length_drop]
  congr 2; omega

theorem rows_take (h : n < l.length) (hk : k ≤ n) :
    ((rows l n).take k).reverse = l.slice (n + 1 - k) (n + 1) := by
  unfold rows List.slice
  rw [List.take_reverse, List.reverse_reverse, List.drop_take, List.drop_drop, List.length_take,
    List.length_drop]
  congr 1
  · omega
  · congr 1; omega

end

/-! ### What the token source and the reducer have to do -/

/-- The port's token source `ts` and reducer `rd` do what the functions `c` do, which `yyparse`
calls. `Rel` relates what the port keeps between two calls (the source, the reducer, the last token
that was fetched and the slots on the stack, the top first) with what the C does (what its functions
read and write, `yyvs`, `yylval` and `yylloc`). `End` relates what is left at the end of a parse. -/
structure Implements {T R σ ν : Type} (ts : pg_lexer.TokenSource T) (rd : driver.Reducer R)
    (c : Yacc.Calls σ ν pg_lexer.diag.PgError)
    (Rel : T → R → pg_lexer.token.Token → List slot.Slot → σ → List ν → Option ν → Int → Prop)
    (End : T → R → σ → Prop) : Prop where
  finish : ∀ {t r last slots s yyvs yylval yylloc}, Rel t r last slots s yyvs yylval yylloc → End t r s
  /-- The location of a token that is shifted. -/
  yylloc : ∀ {t r last slots s yyvs yylval yylloc}, Rel t r last slots s yyvs yylval yylloc →
    (UScalar.hcast .I32 last.start : I32).val = yylloc
  yyerror : ∀ {t r last slots s yyvs yylval yylloc}, Rel t r last slots s yyvs yylval yylloc →
    ∃ src bytes, ts.source t = ok src ∧ core.str.Str.as_bytes src = ok bytes ∧
      errors.syntax_error bytes last = ok (c.yyerror .syntaxError yylloc s) ∧
      errors.memory_exhausted bytes last = ok (c.yyerror .memoryExhausted yylloc s)
  yylex : ∀ {t r last slots s yyvs yylval yylloc res s'}, Rel t r last slots s yyvs yylval yylloc →
    c.yylex s = some (res, s') →
    ∃ sink back x t' sink' back', rd.sink r = ok (sink, back) ∧
      ts.next_token t sink = ok (x, t', sink', back') ∧
      match x, res with
      | .Err e, .error e' => e = e' ∧ End t' (back (back' sink')) s'
      | .Ok token, .ok (yychar, yylval, yylloc) => (token.code.val : Int) = yychar ∧
        ∃ r', rd.fetched (back (back' sink')) token = ok r' ∧
          Rel t' r' token slots s' yyvs (some yylval) yylloc
      | _, _ => False
  shift : ∀ {t r last slots s yyvs yylval yylloc}, Rel t r last slots s yyvs (some yylval) yylloc →
    ∃ slot r', rd.shift r last = ok (slot, r') ∧
      Rel t r' last (slot :: slots) s (yylval :: yyvs) (some yylval) yylloc
  action : ∀ {t r last slots s yyvs yylval yylloc res s'} {rule : U16} {n : Nat}
      {values : Slice slot.Slot} {locs : Slice I32} {loc : I32},
    Rel t r last slots s yyvs yylval yylloc → n ≤ slots.length → n ≤ yyvs.length →
    values.val = (slots.take n).reverse → locs.val.length = n →
    c.action rule.val (yyvs.take n).reverse (locs.val.map (·.val)) loc.val s = some (res, s') →
    ∃ x r', rd.reduce r rule values locs loc = ok (x, r') ∧
      match x, res with
      | .Err e, .error e' => e = e' ∧ End t r' s'
      | .Ok slot, .ok yyval =>
        Rel t r' last (slot :: slots.drop n) s' (yyval :: yyvs.drop n) yylval yylloc
      | _, _ => False

/-! ### The same state in both -/

/-- The port keeps the kind of the lookahead where `yyparse` keeps its code. -/
def SameKind (T : Yacc.Tables) : Option U16 → Option Int → Prop
  | none, none => True
  | some kind, some yychar => yychar ≠ Yacc.YYerror ∧ Yacc.YYTOKEN T yychar = some (kind.val : Int)
  | _, _ => False

/-- The variables of the port's loop. -/
structure Vars (T R : Type) where
  states : Slice U16
  values : Slice slot.Slot
  locs : Slice I32
  tokens : T
  reducer : R
  last : pg_lexer.token.Token
  depth : Usize
  state : U16
  lookahead : Option U16

/-- The port is where `yyparse` is, at yynewstate. -/
structure Same {T R σ ν : Type} (tables : Yacc.Tables)
    (Rel : T → R → pg_lexer.token.Token → List slot.Slot → σ → List ν → Option ν → Int → Prop)
    (v : Vars T R) (st : Yacc.St ν) (s : σ) : Prop where
  values_len : v.values.val.length = v.states.val.length
  locs_len : v.locs.val.length = v.states.val.length
  inside : v.depth.val < v.states.val.length
  yystate : 0 ≤ st.yystate → (v.state.val : Int) = st.yystate
  yyss : st.yyss = (v.states.val.take v.depth.val).reverse.map fun x => (x.val : Int)
  yyls : st.yyls = (rows v.locs.val v.depth.val).map (·.val)
  yyvs : st.yyvs.length = v.depth.val
  rel : Rel v.tokens v.reducer v.last (rows v.values.val v.depth.val) s st.yyvs st.yylval st.yylloc
  yychar : SameKind tables v.lookahead st.yychar
  room : v.depth.val < st.yystacksize
  size : st.yystacksize ≤ Yacc.YYMAXDEPTH

/-! ### `yyparse`'s step, taken apart -/

theorem setstate_cases {σ ν ε : Type} {T : Yacc.Tables} {c : Yacc.Calls σ ν ε} {st : Yacc.St ν}
    {s : σ} {next : Yacc.Next σ ν ε} (h : Yacc.yysetstate T c st s = some next)
    (hroom : st.yyss.length < st.yystacksize) (hsize : st.yystacksize ≤ Yacc.YYMAXDEPTH) :
    0 ≤ st.yystate ∧
    ((st.yyss.length + 1 = 10000 ∧ next = .stop (.error (c.yyerror .memoryExhausted st.yylloc s)) s) ∨
    (st.yyss.length + 1 < 10000 ∧ st.yystate = T.YYFINAL ∧ next = .stop (.ok ()) s) ∨
    (st.yyss.length + 1 < 10000 ∧ st.yystate ≠ T.YYFINAL ∧
      ∃ k, st.yyss.length + 1 < k ∧ k ≤ Yacc.YYMAXDEPTH ∧
        Yacc.yybackup T c { st with yyss := st.yystate :: st.yyss, yystacksize := k } s =
          some next)) := by
  unfold Yacc.yysetstate at h
  unfold Yacc.YYMAXDEPTH at *
  split at h
  · cases h
  next hstate =>
  refine ⟨by omega, ?_⟩
  simp only [List.length_cons] at h
  split at h
  · cases h
  split at h
  · split at h
    · exact .inl ⟨by omega, (Option.some.inj h).symm⟩
    · split at h
      · cases h
      split at h
      · next hf => exact .inr (.inl ⟨by omega, hf, (Option.some.inj h).symm⟩)
      · next hf => exact .inr (.inr ⟨by omega, hf, _, by omega, by omega, h⟩)
  · split at h
    · next hf => exact .inr (.inl ⟨by omega, hf, (Option.some.inj h).symm⟩)
    · next hf => exact .inr (.inr ⟨by omega, hf, _, by omega, hsize, h⟩)

/-- `yyparse` goes on with what the port calls `action`. -/
def Does {σ ν ε : Type} (T : Yacc.Tables) (c : Yacc.Calls σ ν ε) (st : Yacc.St ν) (s : σ)
    (next : Yacc.Next σ ν ε) : driver.Action → Prop
  | .Error => next = Yacc.yyerrlab c st s
  | .Reduce rule => Yacc.yyreduce T c st s rule.val = some next
  | .Shift state => ∃ yylval, st.yylval = some yylval ∧ next = .go { st with
      yystate := state.val
      yyvs := yylval :: st.yyvs
      yyls := st.yylloc :: st.yyls
      yychar := none } s

section
variable {G T R σ ν : Type} {g : pg_grammar_tables.grammar.Grammar G} {tables : Yacc.Tables}
  {ts : pg_lexer.TokenSource T} {rd : driver.Reducer R} {c : Yacc.Calls σ ν pg_lexer.diag.PgError}
  {Rel : T → R → pg_lexer.token.Token → List slot.Slot → σ → List ν → Option ν → Int → Prop}
  {End : T → R → σ → Prop}

theorem does_default (hg : Reads g tables) {state : U16} {st : Yacc.St ν} {s : σ}
    {next : Yacc.Next σ ν pg_lexer.diag.PgError} (hs : (state.val : Int) = st.yystate)
    (h : Yacc.yydefault tables c st s = some next) :
    ∃ a, driver.default_action g state = ok a ∧ Does tables c st s next a := by
  unfold Yacc.yydefault at h
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff] at h
  obtain ⟨v, hv, h⟩ := h
  obtain ⟨rule, hrule, ha⟩ := default_action_eq hg (hs ▸ hv)
  refine ⟨_, ha, ?_⟩
  split
  · next h0 => rw [ite_eq_left h0] at h; exact (Option.some.inj h).symm
  · next h0 => rw [ite_eq_right h0] at h; rwa [← hrule] at h

/-- yybackup needs a token's kind. -/
theorem yybackup'_token {σ ν ε : Type} {T : Yacc.Tables} {c : Yacc.Calls σ ν ε} {st : Yacc.St ν}
    {s : σ} {yyn yychar : Int} {next : Yacc.Next σ ν ε}
    (h : Yacc.yybackup' T c st s yyn yychar = some next) :
    yychar ≠ Yacc.YYerror ∧ ∃ kind, Yacc.YYTOKEN T yychar = some kind := by
  unfold Yacc.yybackup' at h
  split at h
  · cases h
  next hne =>
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff] at h
  obtain ⟨kind, hk, _⟩ := h
  exact ⟨hne, kind, hk⟩

/-- The end of the input is a token of its own, whatever its code. -/
theorem YYTOKEN_max {T : Yacc.Tables} {yychar : Int} :
    Yacc.YYTOKEN T (max yychar 0) = Yacc.YYTOKEN T yychar := by
  unfold Yacc.YYTOKEN
  by_cases h0 : yychar ≤ 0
  · rw [ite_eq_left (by omega), ite_eq_left h0]
  · rw [ite_eq_right (by omega), ite_eq_right h0, show max yychar 0 = yychar by omega]

theorem SameKind.some {T : Yacc.Tables} {kind : U16} {yychar : Int} (hne : yychar ≠ Yacc.YYerror)
    (hk : Yacc.YYTOKEN T yychar = some (kind.val : Int)) :
    SameKind T (some kind) (some (max yychar 0)) := by
  refine ⟨?_, YYTOKEN_max.trans hk⟩
  unfold Yacc.YYerror at *; omega

/-- With the lookahead, whose code is `yychar`. -/
theorem does_table (hg : Reads g tables) {state kind : U16} {pact : I32} {st : Yacc.St ν} {s : σ}
    {yychar : Int} {next : Yacc.Next σ ν pg_lexer.diag.PgError}
    (hs : (state.val : Int) = st.yystate) (hp : pact.val ≤ 2147418112)
    (hk : Yacc.YYTOKEN tables yychar = some (kind.val : Int))
    (h : Yacc.yybackup' tables c st s pact.val yychar = some next) :
    ∃ a, driver.table_action g state pact kind = ok a ∧
      Does tables c { st with yychar := some (max yychar 0) } s next a := by
  unfold Yacc.yybackup' at h
  split at h
  · cases h
  rw [hk] at h
  simp only [Option.bind_eq_bind, Option.bind_some, Option.bind_eq_some_iff] at h
  obtain ⟨e, he, h⟩ := h
  have ht := table_action_eq (state := state) hg hp he
  cases e with
  | none =>
    obtain ⟨a, ha, hd⟩ := does_default (state := state) (c := c) (s := s) (next := next) hg
      (st := { st with yychar := some (max yychar 0) }) hs h
    exact ⟨a, ht.trans ha, hd⟩
  | some a =>
    obtain ⟨action, ha, hact⟩ := ht
    refine ⟨action, ha, ?_⟩
    dsimp only at h
    cases action with
    | Shift n =>
      obtain ⟨h1, h2⟩ := hact
      rw [ite_eq_right (by omega)] at h
      simp only [Option.bind_eq_some_iff] at h
      obtain ⟨v, hv, h⟩ := h
      exact ⟨v, hv, by rw [h2]; exact (Option.some.inj h).symm⟩
    | Reduce rule =>
      obtain ⟨h1, h2, h3⟩ := hact
      rw [ite_eq_left h1, ite_eq_right h2, ← h3] at h
      exact h
    | Error =>
      obtain ⟨h1, h2⟩ := hact
      rw [ite_eq_left h1, ite_eq_left h2] at h
      exact (Option.some.inj h).symm

/-- What `decide` returns for yybackup, which gives `next`: an error of the scanner, or an action,
with the lookahead as it is then. -/
theorem decide_eq (hg : Reads g tables) (hi : Implements ts rd c Rel End) {state : U16} {t : T} {r : R}
    {lookahead : Option U16} {last : pg_lexer.token.Token} {slots : List slot.Slot} {st : Yacc.St ν}
    {s : σ} {next : Yacc.Next σ ν pg_lexer.diag.PgError} (hs : (state.val : Int) = st.yystate)
    (hrel : Rel t r last slots s st.yyvs st.yylval st.yylloc)
    (hla : SameKind tables lookahead st.yychar)
    (h : Yacc.yybackup tables c st s = some next) :
    (∃ e t' r' lookahead' s', driver.decide g ts rd state t r lookahead last =
        ok (.Err e, t', r', lookahead', last) ∧ next = .stop (.error e) s' ∧ End t' r' s') ∨
    (∃ a t' r' lookahead' last' yychar yylval yylloc s',
      driver.decide g ts rd state t r lookahead last = ok (.Ok a, t', r', lookahead', last') ∧
      Does tables c { st with yychar, yylval, yylloc } s' next a ∧
      Rel t' r' last' slots s' st.yyvs yylval yylloc ∧ SameKind tables lookahead' yychar) := by
  obtain ⟨ninf, hninf, hninf'⟩ := hg.YYPACT_NINF
  unfold Yacc.yybackup at h
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff] at h
  obtain ⟨v, hv, h⟩ := h
  obtain ⟨pact, hpact, rfl, hle⟩ := hg.pact state _ (hs ▸ hv)
  unfold driver.decide
  rw [hpact, bind_ok, hninf, bind_ok]
  by_cases hN : pact = ninf
  · -- yydefault, without a lookahead.
    rw [ite_eq_left (by rw [hN, hninf'])] at h
    obtain ⟨a, ha, hd⟩ := does_default (state := state) hg hs h
    rw [ite_eq_left hN, ha, bind_ok]
    exact .inr ⟨a, t, r, lookahead, last, _, _, _, s, rfl, hd, hrel, hla⟩
  · rw [ite_eq_right (fun h => hN (IScalar.eq_of_val_eq (by rw [h, hninf'])))] at h
    rw [ite_eq_right hN]
    unfold driver.fetch
    -- Any code of a token that is not `YYerror` has a kind that the port can keep.
    cases lookahead with
    | some kind =>
      cases hy : st.yychar with
      | none => rw [hy] at hla; exact hla.elim
      | some yychar =>
        rw [hy] at hla h
        obtain ⟨hne, hk⟩ := hla
        dsimp only at h
        obtain ⟨a, ha, hd⟩ := does_table (state := state) hg hs hle hk h
        simp only [bind_ok, uncurry_apply_pair, branch_Ok, ha]
        exact .inr ⟨a, t, r, some kind, last, _, _, _, s, rfl, hd, hrel, .some hne hk⟩
    | none =>
      cases hy : st.yychar with
      | some yychar => rw [hy] at hla; exact hla.elim
      | none =>
        rw [hy] at h
        simp only [Option.bind_eq_some_iff] at h
        obtain ⟨⟨res, s'⟩, hlex, h⟩ := h
        obtain ⟨sink, back, x, t', sink', back', hsink, htoken, hx⟩ := hi.yylex hrel hlex
        simp only [hsink, htoken, bind_ok, uncurry_apply_pair]
        cases x with
        | Err e =>
          cases res with
          | ok _ => exact hx.elim
          | error e' =>
            obtain ⟨rfl, hend⟩ := hx
            simp only [branch_Err, from_residual_Err, bind_ok, uncurry_apply_pair]
            exact .inl ⟨e, t', _, none, s', rfl, (Option.some.inj h).symm, hend⟩
        | Ok token =>
          cases res with
          | error _ => exact hx.elim
          | ok res =>
            obtain ⟨yychar, yylval, yylloc⟩ := res
            obtain ⟨rfl, r', hfetched, hrel'⟩ := hx
            dsimp only at h
            obtain ⟨hne, k, hk⟩ := yybackup'_token h
            obtain ⟨kind, hkind, rfl⟩ := hg.translate _ _ hk
            obtain ⟨a, ha, hd⟩ := does_table (state := state) (c := c) (s := s') (next := next) hg
              (st := { st with yylval := some yylval, yylloc := yylloc }) hs hle hk h
            simp only [branch_Ok, hfetched, hkind, bind_ok, uncurry_apply_pair, ha]
            exact .inr ⟨a, t', r', some kind, token, _, _, _, s', rfl, hd, hrel', .some hne hk⟩

/-- The port's loop. -/
abbrev loop (g : pg_grammar_tables.grammar.Grammar G) (ts : pg_lexer.TokenSource T)
    (rd : driver.Reducer R) (v : Vars T R) :=
  driver.run_loop g ts rd v.states v.values v.locs v.tokens v.reducer v.last v.depth v.state
    v.lookahead

/-- What the port's loop returns when `yyparse` ends with `result`; the slices have `n` rows. -/
def Ends (End : T → R → σ → Prop) (n : Nat) (result : Except pg_lexer.diag.PgError Unit) (s : σ) :
    core.result.Result driver.Stop pg_lexer.diag.PgError × Slice U16 × Slice slot.Slot × Slice I32 ×
      T × R × pg_lexer.token.Token → Prop
  | (x, states, values, locs, t, r, _) =>
    states.val.length = n ∧ values.val.length = n ∧ locs.val.length = n ∧ End t r s ∧
    match x, result with
    | .Ok .Accepted, .ok () => True
    | .Err e, .error e' => e = e'
    | _, _ => False

theorem full_eq {depth size : Usize} (h : depth.val < size.val) :
    driver.full depth size = ok (decide (depth.val + 1 ≥ size.val ∧ size.val < 10000)) := by
  obtain ⟨d, hd, hd'⟩ := ok_of_spec (Usize.add_spec (x := depth) (y := 1#usize) (by scalar_tac))
  replace hd' : d.val = depth.val + 1 := hd'
  unfold driver.full
  rw [hd, bind_ok]
  have hm : (size < driver.YYMAXDEPTH) ↔ size.val < 10000 := by
    unfold driver.YYMAXDEPTH; scalar_tac
  by_cases h1 : d ≥ size
  · rw [ite_eq_left h1]
    congr 1
    rw [decide_eq_decide, hm]
    constructor
    · intro h2; exact ⟨by scalar_tac, h2⟩
    · exact fun h2 => h2.2
  · rw [ite_eq_right h1]
    congr 1
    symm
    rw [decide_eq_false_iff_not]
    intro h2; apply h1; scalar_tac

theorem index_range {α : Type} {l : Slice α} {a b : Usize} (h : a.val ≤ b.val)
    (hb : b.val ≤ l.val.length) :
    ∃ s, core.slice.index.Slice.index (core.slice.index.SliceIndexRangeUsizeSlice α) l
      { start := a, «end» := b } = ok s ∧ s.val = l.val.slice a.val b.val := by
  refine ⟨.from (l.val.slice a.val b.val) (by scalar_tac), ?_, by simp⟩
  show core.slice.index.SliceIndexRangeUsizeSlice.index _ _ = _
  unfold core.slice.index.SliceIndexRangeUsizeSlice.index
  rw [ite_eq_left (show a ≤ b ∧ b ≤ l.length by constructor <;> scalar_tac)]

theorem update_eq {α : Type} {l : Slice α} {i : Usize} {x : α} (h : i.val < l.val.length) :
    ∃ s, Slice.update l i x = ok s ∧ s.val = l.val.set i.val x := by
  obtain ⟨s, hs, rfl⟩ := ok_of_spec (Slice.update_spec l i x h)
  exact ⟨_, hs, Slice.set_val_eq l i x⟩

/-- The states after row `depth` is written. -/
theorem states_push {l : List U16} {n : Nat} {x : U16} (h : n < l.length) :
    ((l.set n x).take (n + 1)).reverse = x :: (l.take n).reverse := by
  rw [List.take_succ_eq_append_getElem (by simpa using h), List.getElem_set_self,
    List.take_set_of_le (Nat.le_refl _)]
  simp

/-- The state under the top `k`. -/
theorem states_below {l : List U16} {n k : Nat} (h : n < l.length) (hk : k ≤ n) :
    ((l.take (n + 1)).reverse.map fun x : U16 => (x.val : Int))[k]? =
      some ((l[n - k]'(by omega)).val : Int) := by
  rw [List.getElem?_map, List.getElem?_reverse (by simp; omega), List.length_take,
    show min (n + 1) l.length - 1 - k = n - k by omega, List.getElem?_take_of_lt (by omega),
    List.getElem?_eq_getElem (by omega)]
  rfl

/-- What the port does for yyreduce, call by call. -/
theorem reduce_eq (hg : Reads g tables) (hi : Implements ts rd c Rel End) {v : Vars T R}
    {st : Yacc.St ν} {s s₁ : σ} {next : Yacc.Next σ ν pg_lexer.diag.PgError} {rule : U16} {t : T}
    {r : R} {last : pg_lexer.token.Token} {lookahead : Option U16} {yychar : Option Int}
    {yylval : Option ν} {yylloc : Int} {k : Nat} {depth1 : Usize}
    (hsame : Same tables Rel v st s) (hstate : (v.state.val : Int) = st.yystate)
    (hdepth : depth1.val = v.depth.val + 1) (hroom : depth1.val < v.states.val.length)
    (hrel : Rel t r last (rows v.values.val v.depth.val) s₁ st.yyvs yylval yylloc)
    (hla : SameKind tables lookahead yychar) (hk : depth1.val < k) (hk' : k ≤ Yacc.YYMAXDEPTH)
    (h : Yacc.yyreduce tables c { st with
      yyss := st.yystate :: st.yyss, yystacksize := k, yychar, yylval, yylloc } s₁ rule.val =
        some next) :
    ∃ len base rhs loc args x r', g.r2 rule = ok len ∧
      depth1 - core.convert.num.FromUsizeU8.from len = ok base ∧
      core.slice.index.Slice.index (core.slice.index.SliceIndexRangeUsizeSlice I32) v.locs
        { start := base, «end» := depth1 } = ok rhs ∧
      driver.default_location rhs = ok loc ∧
      core.slice.index.Slice.index (core.slice.index.SliceIndexRangeUsizeSlice slot.Slot) v.values
        { start := base, «end» := depth1 } = ok args ∧
      rd.reduce r rule args rhs loc = ok (x, r') ∧
      match x with
      | .Err e => ∃ s', next = .stop (.error e) s' ∧ End t r' s'
      | .Ok slot => ∃ values locs i below state st' s', Slice.update v.values base slot = ok values ∧
        Slice.update v.locs base loc = ok locs ∧ base - 1#usize = ok i ∧
        Slice.index_usize (Slice.set v.states v.depth v.state) i = ok below ∧
        driver.goto g rule below = ok state ∧ next = .go st' s' ∧
        Same tables Rel ⟨Slice.set v.states v.depth v.state, values, locs, t, r', last, base, state,
          lookahead⟩ st' s' := by
  have hv := hsame.values_len
  have hl := hsame.locs_len
  have hin := hsame.inside
  unfold Yacc.yyreduce at h
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff] at h
  obtain ⟨yylen, h2, h⟩ := h
  obtain ⟨len, hlen, rfl⟩ := hg.r2 _ _ h2
  simp only [Int.toNat_natCast] at h
  split at h
  · cases h
  next hle =>
  rw [hsame.yyvs] at hle
  simp only [Option.bind_eq_some_iff] at h
  obtain ⟨⟨res, s'⟩, hact, h⟩ := h
  have hfrom : (core.convert.num.FromUsizeU8.from len).val = len.val := by scalar_tac
  obtain ⟨base, hbase, hbase'⟩ := ok_of_spec (Usize.sub_spec (x := depth1)
    (y := core.convert.num.FromUsizeU8.from len) (by scalar_tac))
  have hbase' : base.val = v.depth.val + 1 - len.val := by scalar_tac
  obtain ⟨rhs, hrhs, hrhs'⟩ := index_range (l := v.locs) (a := base) (b := depth1) (by omega)
    (by omega)
  obtain ⟨args, hargs, hargs'⟩ := index_range (l := v.values) (a := base) (b := depth1) (by omega)
    (by omega)
  rw [hbase', hdepth, ← rows_take (by omega) (by omega)] at hrhs' hargs'
  obtain ⟨loc, hloc, hloc'⟩ := default_location_eq rhs
  have hyyls : (st.yyls.take len.val).reverse = rhs.val.map (·.val) := by
    rw [hsame.yyls, hrhs', List.map_reverse, List.map_take]
  rw [hyyls, ← hloc'] at hact h
  obtain ⟨x, r', hx, hres⟩ := hi.action hrel (n := len.val)
    (by rw [rows_length (by omega)]; omega) (by rw [hsame.yyvs]; omega) hargs'
    (by rw [hrhs']; simp [rows_length (show v.depth.val < v.locs.val.length by omega)]; omega) hact
  refine ⟨len, base, rhs, loc, args, x, r', hlen, hbase, hrhs, hloc, hargs, hx, ?_⟩
  cases x with
  | Err e =>
    cases res with
    | ok _ => exact hres.elim
    | error e' =>
      obtain ⟨rfl, hend⟩ := hres
      exact ⟨s', (Option.some.inj h).symm, hend⟩
  | Ok slot =>
    cases res with
    | error _ => exact hres.elim
    | ok yyval =>
      have hyyss : st.yystate :: st.yyss =
          ((Slice.set v.states v.depth v.state).val.take (v.depth.val + 1)).reverse.map
            fun x : U16 => (x.val : Int) := by
        rw [Slice.set_val_eq, states_push hin, List.map_cons, ← hsame.yyss, hstate]
      have hset : (Slice.set v.states v.depth v.state).val.length = v.states.val.length := by simp
      simp only [Option.bind_eq_some_iff] at h
      obtain ⟨below, hbelow, yystate, hgoto, h⟩ := h
      rw [hyyss, states_below (by omega) (by omega)] at hbelow
      obtain rfl := Option.some.inj hbelow
      obtain ⟨values, hvalues, hvalues'⟩ := update_eq (l := v.values) (i := base) (x := slot)
        (by omega)
      obtain ⟨locs, hlocs, hlocs'⟩ := update_eq (l := v.locs) (i := base) (x := loc) (by omega)
      obtain ⟨i, hi, hi'⟩ := ok_of_spec (Usize.sub_spec (x := base) (y := 1#usize) (by scalar_tac))
      have hi' : i.val = v.depth.val - len.val := by scalar_tac
      obtain ⟨b, hb, hb'⟩ := ok_of_spec (Slice.index_usize_spec
        (Slice.set v.states v.depth v.state) i (by show i.val < List.length _; omega))
      simp only [← hi', ← hb'] at hgoto
      obtain ⟨state, hs, hs'⟩ := goto_eq hg hgoto
      refine ⟨values, locs, i, b, state, _, s', hvalues, hlocs, hi, hb, hs,
        (Option.some.inj h).symm, ?_⟩
      have hd : v.depth.val - len.val = base.val - 1 := by omega
      refine { values_len := ?_, locs_len := ?_, inside := ?_, yystate := hs', yyss := ?_,
               yyls := ?_, yyvs := ?_, rel := ?_, yychar := hla, room := ?_, size := hk' }
      · show values.val.length = List.length _
        rw [hvalues', List.length_set, hset, hv]
      · show locs.val.length = List.length _
        rw [hlocs', List.length_set, hset, hl]
      · show base.val < List.length _
        rw [hset]; omega
      · show (st.yystate :: st.yyss).drop len.val = _
        rw [hyyss, ← List.map_drop, List.drop_reverse, List.take_take, List.length_take, hset]
        congr 4; dsimp only; omega
      · show loc.val :: st.yyls.drop len.val = (rows locs.val base.val).map _
        rw [hlocs', rows_set (by omega) (by omega), hsame.yyls, ← List.map_drop, rows_drop (by omega),
          hd]
        rfl
      · show (yyval :: st.yyvs.drop len.val).length = base.val
        rw [List.length_cons, List.length_drop, hsame.yyvs]; omega
      · show Rel t r' last (rows values.val base.val) s' (yyval :: st.yyvs.drop len.val) yylval yylloc
        rw [hvalues', rows_set (by omega) (by omega), ← hd, ← rows_drop (by omega)]
        exact hres
      · show base.val < k
        omega

theorem not_full {depth : Usize} {states : Slice U16} (h : depth.val < states.val.length)
    (hroom : depth.val + 1 < states.val.length ∨ 10000 ≤ states.val.length) :
    driver.full depth (Slice.len states) = ok false := by
  have hlen : (Slice.len states).val = states.val.length := by scalar_tac
  rw [full_eq (by omega), hlen]
  congr 1
  rw [decide_eq_false_iff_not]
  omega

theorem Same.length {v : Vars T R} {st : Yacc.St ν} {s : σ} (h : Same tables Rel v st s) :
    st.yyss.length = v.depth.val := by
  have := h.inside
  rw [h.yyss]; simp; omega

theorem box_eq (e : pg_lexer.diag.PgError) :
    core.convert.IntoFrom.into (Box.Insts.CoreConvertFrom pg_lexer.diag.PgError) e = ok e := rfl

/-- Where a pass of the port's loop leads when `yyparse` goes on with `next`. -/
def Follows (g : pg_grammar_tables.grammar.Grammar G) (tables : Yacc.Tables)
    (ts : pg_lexer.TokenSource T) (rd : driver.Reducer R)
    (Rel : T → R → pg_lexer.token.Token → List slot.Slot → σ → List ν → Option ν → Int → Prop)
    (End : T → R → σ → Prop) (v : Vars T R) : Yacc.Next σ ν pg_lexer.diag.PgError → Prop
  | .go st' s' => ∃ v', loop g ts rd v = loop g ts rd v' ∧ Same tables Rel v' st' s' ∧
      v'.states.val.length = v.states.val.length
  | .stop result s' => ∃ x, loop g ts rd v = ok x ∧ Ends End v.states.val.length result s' x

/-- One pass of the port's loop is one of `yyparse`, unless the port's stacks are full. -/
theorem pass (hg : Reads g tables) (hi : Implements ts rd c Rel End) {v : Vars T R}
    {st : Yacc.St ν} {s : σ} {next : Yacc.Next σ ν pg_lexer.diag.PgError}
    (hsame : Same tables Rel v st s)
    (hroom : v.depth.val + 1 < v.states.val.length ∨ 10000 ≤ v.states.val.length)
    (h : Yacc.yysetstate tables c st s = some next) :
    Follows g tables ts rd Rel End v next := by
  have hv := hsame.values_len
  have hl := hsame.locs_len
  have hin := hsame.inside
  have hlen := hsame.length
  obtain ⟨h0, hcases⟩ := setstate_cases h (by rw [hlen]; exact hsame.room) hsame.size
  rw [hlen] at hcases
  have hstate := hsame.yystate h0
  have hset : (Slice.set v.states v.depth v.state).val.length = v.states.val.length := by simp
  obtain ⟨d, hd, hd'⟩ := ok_of_spec (Usize.add_spec (x := v.depth) (y := 1#usize) (by scalar_tac))
  replace hd' : d.val = v.depth.val + 1 := hd'
  obtain ⟨old, hold, _⟩ := ok_of_spec (Slice.index_usize_spec v.states v.depth hin)
  obtain ⟨final, hfinal, hfinal'⟩ := hg.YYFINAL
  have hmax : (d ≥ driver.YYMAXDEPTH) ↔ 10000 ≤ v.depth.val + 1 := by
    unfold driver.YYMAXDEPTH; scalar_tac
  have hf : v.state = final ↔ st.yystate = tables.YYFINAL := by
    rw [← hstate, ← hfinal']
    exact ⟨fun h => by rw [h], fun h => UScalar.eq_of_val_eq (by omega)⟩
  have hfull := not_full hin hroom
  have hloop := driver.run_loop.eq_def g ts rd v.states v.values v.locs v.tokens v.reducer v.last
    v.depth v.state v.lookahead
  simp only [hfull, bind_ok, bind_tc_ok, Slice.index_mut_usize, hold, hd, uncurry_apply_pair,
    hfinal, Bool.false_eq_true, ite_false] at hloop
  rcases hcases with ⟨hd10, rfl⟩ | ⟨hd10, hfin, rfl⟩ | ⟨hd10, hfin, k, hk, hk', hback⟩
  · -- "memory exhausted"
    obtain ⟨src, bytes, hsrc, hbytes, _, herr⟩ := hi.yyerror hsame.rel
    rw [ite_eq_left (hmax.mpr (by omega))] at hloop
    simp only [hsrc, hbytes, herr, box_eq, bind_ok] at hloop
    exact ⟨_, hloop, hset, hv, hl, hi.finish hsame.rel, rfl⟩
  · -- yyacceptlab
    rw [ite_eq_right (fun h => by have := hmax.mp h; omega), ite_eq_left (hf.mpr hfin)] at hloop
    exact ⟨_, hloop, hset, hv, hl, hi.finish hsame.rel, trivial⟩
  · rw [ite_eq_right (fun h => by have := hmax.mp h; omega),
      ite_eq_right (fun h => hfin (hf.mp h))] at hloop
    have hroom : d.val < v.states.val.length := by omega
    rcases decide_eq hg hi (state := v.state) (st := { st with
        yyss := st.yystate :: st.yyss, yystacksize := k }) hstate hsame.rel hsame.yychar hback with
      ⟨e, t', r', lookahead', s', hdec, rfl, hend⟩ |
      ⟨a, t', r', lookahead', last', yychar, yylval, yylloc, s', hdec, hdoes, hrel, hla⟩
    · -- An error that the scanner raises.
      simp only [hdec, bind_ok, uncurry_apply_pair, branch_Err, from_residual_Err] at hloop
      exact ⟨_, hloop, hset, hv, hl, hend, rfl⟩
    · simp only [hdec, bind_ok, uncurry_apply_pair, branch_Ok] at hloop
      cases a with
      | Error =>
        obtain rfl := hdoes
        obtain ⟨src, bytes, hsrc, hbytes, herr, _⟩ := hi.yyerror hrel
        simp only [hsrc, hbytes, herr, box_eq, bind_ok] at hloop
        exact ⟨_, hloop, hset, hv, hl, hi.finish hrel, rfl⟩
      | Shift state =>
        obtain ⟨val, hval, rfl⟩ := hdoes
        dsimp only at hval
        subst hval
        obtain ⟨slot, r'', hshift, hrel'⟩ := hi.shift hrel
        obtain ⟨values, hvalues, hvalues'⟩ := update_eq (l := v.values) (i := d) (x := slot)
          (by omega)
        obtain ⟨locs, hlocs, hlocs'⟩ := update_eq (l := v.locs) (i := d)
          (x := UScalar.hcast .I32 last'.start) (by omega)
        simp only [hshift, hvalues, hlocs, bind_ok, lift_eq, uncurry_apply_pair] at hloop
        have hd1 : d.val - 1 = v.depth.val := by omega
        refine ⟨⟨Slice.set v.states v.depth v.state, values, locs, t', r'', last', d, state, none⟩,
          hloop, ?_, hset⟩
        refine { values_len := ?_, locs_len := ?_, inside := ?_, yystate := fun _ => rfl, yyss := ?_,
                 yyls := ?_, yyvs := ?_, rel := ?_, yychar := trivial, room := ?_, size := hk' }
        · show values.val.length = List.length _
          rw [hvalues', List.length_set, hset, hv]
        · show locs.val.length = List.length _
          rw [hlocs', List.length_set, hset, hl]
        · show d.val < List.length _
          rw [hset]; exact hroom
        · show st.yystate :: st.yyss = ((Slice.set v.states v.depth v.state).val.take d.val).reverse.map _
          rw [Slice.set_val_eq, hd', states_push hin, List.map_cons, ← hsame.yyss, hstate]
        · show yylloc :: st.yyls = (rows locs.val d.val).map _
          rw [hlocs', rows_set (by omega) (by omega), hd1, List.map_cons, ← hsame.yyls,
            hi.yylloc hrel]
        · show (val :: st.yyvs).length = d.val
          rw [List.length_cons, hsame.yyvs, hd']
        · show Rel t' r'' last' (rows values.val d.val) s' (val :: st.yyvs) (some val) yylloc
          rw [hvalues', rows_set (by omega) (by omega), hd1]
          exact hrel'
        · show d.val < k
          omega
      | Reduce rule =>
        obtain ⟨len, base, rhs, loc, args, x, r'', hlen', hbase, hrhs, hloc, hargs, hred, hx⟩ :=
          reduce_eq hg hi hsame hstate hd' hroom hrel hla (by omega) hk' hdoes
        simp only [hlen', hbase, hrhs, hloc, hargs, hred, bind_ok, lift_eq, uncurry_apply_pair]
          at hloop
        cases x with
        | Err e =>
          obtain ⟨s'', rfl, hend⟩ := hx
          simp only [branch_Err, from_residual_Err, bind_ok] at hloop
          exact ⟨_, hloop, hset, hv, hl, hend, rfl⟩
        | Ok slot =>
          obtain ⟨values, locs, i, below, state, st', s'', hvalues, hlocs, hi1, hbelow, hgoto, rfl,
            hsame'⟩ := hx
          simp only [branch_Ok, hvalues, hlocs, hi1, hbelow, hgoto, bind_ok] at hloop
          exact ⟨_, hloop, hsame', hset⟩

end

end Driver
