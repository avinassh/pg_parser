/-
`yyparse` on tables that pass the checks: it does nothing that C leaves undefined, it ends, and
what it accepts is a sentence of the grammar.
-/
import PgDriver.Cert.Names
open Bison Cert

namespace Yacc

/-- What `yyparse` needs of the functions that it calls. `OK` holds of what they read and write
between two calls. `μ` bounds the number of tokens that are left: a call of the scanner that returns
a token other than the end of the input lowers it, and an action does not raise it. -/
structure Calls.Total {σ ν ε : Type} (c : Calls σ ν ε) (T : Tables) (OK : σ → Prop) (μ : σ → Nat) :
    Prop where
  yylex : ∀ s, OK s → ∃ r s', c.yylex s = some (r, s') ∧
    ∀ yychar yylval yylloc, r = .ok (yychar, yylval, yylloc) →
      OK s' ∧ yychar ≠ YYerror ∧ (0 < yychar → μ s' < μ s)
  action : ∀ s yyn yyvs yyls yyloc, OK s → T.yyr2.get? yyn = some (yyvs.length : Int) →
    yyls.length = yyvs.length →
    ∃ r s', c.action yyn yyvs yyls yyloc s = some (r, s') ∧
      ∀ yyval, r = .ok yyval → OK s' ∧ μ s' ≤ μ s

/-- `yyparse` has accepted what the calls from `s₀` to `s` read: the tokens before the end of the
input, which is the last one, are derived from `start` by the rules that it reduced by, in this
order. -/
def Accepted {σ ν ε : Type} (c : Calls σ ν ε) (G : List Bison.Rule) (start : String)
    (token : Int → Option String) (s₀ s : σ) : Prop :=
  ∃ codes last w rs, c.Reaches s₀ (codes ++ [last]) (rs.map fun i : Nat => (i : Int) + 2) s ∧
    last ≤ 0 ∧ codes.map token = w.map some ∧ Phrase G start w rs

end Yacc

namespace Bison

theorem Phrases.concat {G : List Rule} {A : String} {v : List String} {ss : List Nat}
    (h : Phrase G A v ss) : ∀ {As : List String} {w : List String} {rs : List Nat},
    Phrases G As w rs → Phrases G (As ++ [A]) (w ++ v) (rs ++ ss)
  | _, _, _, .nil => by simpa using Phrases.cons h .nil
  | _, _, _, .cons h₁ h₂ => by simpa [List.append_assoc] using Phrases.cons h₁ (Phrases.concat h h₂)

end Bison

namespace Cert

/-! ### Derivations of the symbols on the stack -/

/-- The symbols of the states on the stack, all but the lowest, derive the tokens `w`. -/
inductive Derived (d : Data) (G : List Bison.Rule) (names : Nat → String) :
    List Nat → List String → List Nat → Prop
  | base (u : Nat) : Derived d G names [u] [] []
  | push {t u : Nat} {S : List Nat} {w v : List String} {rs ss : List Nat} :
      Derived d G names (u :: S) w rs → Phrase G (names (d.symbol t)) v ss →
      Derived d G names (t :: u :: S) (w ++ v) (rs ++ ss)

theorem Derived.pop {d : Data} {G : List Bison.Rule} {names : Nat → String} {u : Nat} {U : List Nat} :
    ∀ {P : List Nat} {w : List String} {rs : List Nat}, Derived d G names (P ++ u :: U) w rs →
    ∃ w₁ w₂ rs₁ rs₂, w = w₁ ++ w₂ ∧ rs = rs₁ ++ rs₂ ∧ Derived d G names (u :: U) w₁ rs₁ ∧
      Phrases G ((P.map d.symbol).map names).reverse w₂ rs₂
  | [], w, rs, h => ⟨w, [], rs, [], by simp, by simp, h, .nil⟩
  | t :: P, w, rs, h => by
    have key : ∀ {u' : Nat} {S' : List Nat}, P ++ u :: U = u' :: S' →
        Derived d G names (t :: u' :: S') w rs → ∃ w₁ w₂ rs₁ rs₂, w = w₁ ++ w₂ ∧ rs = rs₁ ++ rs₂ ∧
        Derived d G names (u :: U) w₁ rs₁ ∧
        Phrases G (((t :: P).map d.symbol).map names).reverse w₂ rs₂ := by
      intro u' S' he h
      cases h with
      | push h' hp =>
        rw [← he] at h'
        obtain ⟨w₁, w₂, rs₁, rs₂, rfl, rfl, h₁, h₂⟩ := Derived.pop h'
        refine ⟨w₁, w₂ ++ _, rs₁, rs₂ ++ _, by rw [List.append_assoc], by rw [List.append_assoc], h₁, ?_⟩
        simpa using h₂.concat hp
    cases hc : P ++ u :: U with
    | nil => simp at hc
    | cons u' S' => exact key hc (by rwa [List.cons_append, hc] at h)

end Cert

namespace Yacc
section
variable {σ ν ε : Type} {d : Data} {T : Tables} {G : List Bison.Rule} {start : String}
  {token : Int → Option String} {names : Nat → String} {c : Calls σ ν ε} {OK : σ → Prop}
  {μ : σ → Nat} {s₀ : σ}

/-! ### What holds between two steps -/

/-- The code that `yyparse` keeps for the lookahead token, and the one that the scanner returned. -/
inductive Pending : Option Int → List Int → Prop
  | none : Pending none []
  | some {yychar last : Int} : last ≠ YYerror → yychar = max last 0 → Pending (some yychar) [last]

/-- The state on top is `t`, the states below it are `S`, and `X` are those that `yyss` has. The
symbols on the stack derive the tokens that were shifted, with the rules that were reduced by. -/
structure Running (d : Data) (G : List Bison.Rule) (token : Int → Option String)
    (names : Nat → String) (c : Calls σ ν ε) (OK : σ → Prop) (s₀ : σ)
    (X : List Nat) (st : St ν) (s : σ) (t : Nat) (S : List Nat) : Prop where
  ok : OK s
  yystate : st.yystate = t
  yyss : st.yyss = X.map fun u : Nat => (u : Int)
  yyvs : st.yyvs.length = S.length
  yyls : st.yyls.length = S.length
  room : X.length < st.yystacksize
  size : st.yystacksize ≤ YYMAXDEPTH
  good : d.Good (t :: S)
  notFinal : t ≠ d.final
  yylval : st.yychar.isSome → st.yylval.isSome
  derived : ∃ codes rest w rs, Pending st.yychar rest ∧
    c.Reaches s₀ (codes ++ rest) (rs.map fun i : Nat => (i : Int) + 2) s ∧
    codes.map token = w.map some ∧ Derived d G names (t :: S) w rs

/-- A bound of the calls of the scanner and the shifts that are left. -/
def load (μ : σ → Nat) (yychar : Option Int) (s : σ) : Nat :=
  match yychar with
  | none => 2 * μ s + 2
  | some yychar => if yychar = 0 then 1 else 2 * μ s + 3

/-- What a pass through the automaton leaves: an error, a state with less left to do than `m`, or the
final state. -/
inductive Fine (d : Data) (G : List Bison.Rule) (start : String) (token : Int → Option String)
    (names : Nat → String) (c : Calls σ ν ε) (OK : σ → Prop) (μ : σ → Nat) (s₀ : σ) (m : Nat × Nat) :
    Next σ ν ε → Prop
  | stop {e : ε} {s : σ} : Fine d G start token names c OK μ s₀ m (.stop (.error e) s)
  | go {st : St ν} {s : σ} {t : Nat} {S : List Nat} : Running d G token names c OK s₀ S st s t S →
      load μ st.yychar s < m.1 ∨ load μ st.yychar s = m.1 ∧ d.potential (t :: S) < m.2 →
      Fine d G start token names c OK μ s₀ m (.go st s)
  | done {st : St ν} {s : σ} : st.yystate = d.final → st.yyss.length < st.yystacksize →
      st.yystacksize ≤ YYMAXDEPTH → Accepted c G start token s₀ s →
      Fine d G start token names c OK μ s₀ m (.go st s)

section
variable (hc : Checked d T) (hn : Named d T G start token names) (ht : c.Total T OK μ)
include hc hn ht

theorem yyreduce_fine {st : St ν} {s : σ} {t r : Nat} {S : List Nat}
    (h : Running d G token names c OK s₀ (t :: S) st s t S) (hr : d.Allows t r) :
    ∃ next, yyreduce T c st s r = some next ∧
      Fine d G start token names c OK μ s₀ (load μ st.yychar s, d.potential (t :: S)) next := by
  obtain ⟨lhs, rhs, P, u, U, t', he, hl, h2, hS, hP, hg, hsym, hgood, hlt⟩ := h.good.reduce hc hr
  obtain ⟨codes, rest, w, rs, hrest, hreach, hcodes, hder⟩ := h.derived
  have hlen : S.length + 1 = P.length + (U.length + 1) := by
    simpa using congrArg List.length hS
  have hrhs : rhs.length = P.length := by rw [← hP, List.length_map]
  have hvs := h.yyvs; have hls := h.yyls
  obtain ⟨res, s', hact, hok⟩ := ht.action s r (st.yyvs.take rhs.length).reverse
    (st.yyls.take rhs.length).reverse (YYLLOC_DEFAULT (st.yyls.take rhs.length).reverse) h.ok
    (by rw [h2]; simp; omega) (by simp; omega)
  have hdrop : (st.yyss.drop rhs.length) = (u :: U).map fun u : Nat => (u : Int) := by
    rw [h.yyss, hS, List.map_append, hrhs, List.drop_left' (by simp)]
  have hbelow : st.yyss[rhs.length]? = some (u : Int) := by
    have := congrArg List.head? hdrop
    rwa [List.head?_drop] at this
  unfold yyreduce
  rw [h2]
  simp only [Option.bind_eq_bind, Option.bind_some, Int.toNat_natCast]
  rw [ite_eq_right (by omega)]
  simp only [hact, Option.bind_some]
  cases res with
  | error e => exact ⟨_, rfl, .stop⟩
  | ok yyval =>
    simp only [hbelow, hg, Option.bind_some]
    obtain ⟨hok, hμ⟩ := hok yyval rfl
    refine ⟨_, rfl, .go (t := t') (S := u :: U) ⟨hok, rfl, hdrop, ?_, ?_, ?_, h.size, hgood, ?_, h.yylval, ?_⟩ ?_⟩
    · simp; omega
    · simp; omega
    · have := h.room
      show (u :: U).length < st.yystacksize
      rw [List.length_cons] at this ⊢; omega
    · -- The final state is entered on the end of the input, not on a left-hand side.
      rintro rfl
      obtain ⟨P', hP', hsyms⟩ := hgood.accept hc
      obtain ⟨X, hrule, -, -⟩ := hn.start
      cases P' with
      | nil =>
        have := (List.cons.inj hP').1
        have := hc.final_lt; omega
      | cons f P' =>
        rw [hrule, ← (List.cons.inj hP').1] at hsyms
        have := (List.cons.inj hsyms).1
        omega
    · rw [hS] at hder
      obtain ⟨w₁, w₂, rs₁, rs₂, rfl, rfl, hd₁, hd₂⟩ := hder.pop
      refine ⟨codes, rest, w₁ ++ w₂, rs₁ ++ (rs₂ ++ [r - 2]), hrest, ?_, hcodes, .push hd₁ ?_⟩
      · have := hreach.action hact
        rwa [show ((rs₁ ++ rs₂).map fun i : Nat => (i : Int) + 2) ++ [(r : Int)] =
          (rs₁ ++ (rs₂ ++ [r - 2])).map fun i : Nat => (i : Int) + 2 by
            have := hr.1
            have e : ((r - 2 : Nat) : Int) + 2 = r := by omega
            simp only [List.map_append, List.map_cons, List.map_nil, List.append_assoc, e]] at this
      · have hG := hn.rules r hr.1 hr.2.1
        rw [he] at hG
        have := Phrase.rule hG (by rwa [hP] at hd₂)
        rwa [hsym]
    · -- The scanner has no more tokens left than before.
      show load μ st.yychar s' < _ ∨ load μ st.yychar s' = _ ∧ _
      unfold load
      split
      · dsimp only; omega
      · dsimp only; split <;> omega

theorem yydefault_fine {st : St ν} {s : σ} {t : Nat} {S : List Nat}
    (h : Running d G token names c OK s₀ (t :: S) st s t S) :
    ∃ next, yydefault T c st s = some next ∧
      Fine d G start token names c OK μ s₀ (load μ st.yychar s, d.potential (t :: S)) next := by
  obtain ⟨r, hr, _, hr'⟩ := h.good.default hc
  unfold yydefault
  rw [h.yystate, hr]
  simp only [Option.bind_eq_bind, Option.bind_some]
  by_cases h0 : r = 0
  · rw [ite_eq_left (by omega)]; exact ⟨_, rfl, .stop⟩
  · rw [ite_eq_right (by omega)]
    exact yyreduce_fine hc hn ht h ((hr' h.notFinal).resolve_left h0)

/-- The lookahead's code is `last`, as the scanner returned it or as `yychar` has it. -/
theorem yybackup'_fine {st : St ν} {s : σ} {t b : Nat} {S : List Nat} {last : Int}
    (hl : last ≠ YYerror)
    (h : Running d G token names c OK s₀ (t :: S) { st with yychar := some (max last 0) } s t S)
    (hb : d.rowKey b = b) (hF : subset (d.rowFacts b) (d.own t) = true) :
    ∃ next, yybackup' T c st s ((b : Int) - 2147483648) last = some next ∧
      Fine d G start token names c OK μ s₀
        (load μ (some (max last 0)) s, d.potential (t :: S)) next := by
  have hnt : 2 < d.nt := by
    obtain ⟨X, h1, h2, _⟩ := hn.tokens (-1)
    have : ((2 : Nat) : Int) = X := Option.some.inj h1
    omega
  obtain ⟨X, hX, hXl, hend, hname⟩ : ∃ X : Nat, YYTOKEN T last = some (X : Int) ∧ X < d.nt ∧
      (X = 0 → last ≤ 0) ∧ (3 ≤ X → 0 < last ∧ token last = some (names X)) := by
    unfold YYTOKEN
    by_cases h0 : last ≤ 0
    · exact ⟨0, by rw [ite_eq_left h0]; rfl, by omega, fun _ => h0, by omega⟩
    · obtain ⟨X, h1, h2, h3⟩ := hn.tokens last
      refine ⟨X, by rw [ite_eq_right h0, h1], h2, fun hz => ?_, fun h3' => ?_⟩
      · have := (h3 (by omega) (by omega)).2 hz; omega
      · exact ⟨by omega, (h3 (by omega) (by omega)).1⟩
  unfold yybackup'
  rw [ite_eq_right hl, hX]
  simp only [Option.bind_eq_bind, Option.bind_some]
  rcases h.good.token hc hb hF hXl with he | ⟨a, he, _, _, ha⟩
  · rw [he]
    exact yydefault_fine hc hn ht h
  · rw [he]
    simp only [Option.bind_some]
    rcases ha with rfl | ⟨r, rfl, hr⟩ | ⟨t', rfl, h0, _, hsym, h3, hgood⟩
    · have := hc.tableNinf_le
      rw [ite_eq_left (by rw [hc.tableNinf]; omega), ite_eq_left rfl]
      exact ⟨_, rfl, .stop⟩
    · rw [ite_eq_left (by omega)]
      split
      · exact ⟨_, rfl, .stop⟩
      · rw [Int.neg_neg]; exact yyreduce_fine hc hn ht h hr
    · rw [ite_eq_right (by omega)]
      obtain ⟨v, hv⟩ := Option.isSome_iff_exists.mp (h.yylval rfl)
      obtain ⟨codes, rest, w, rs, hrest, hreach, hcodes, hder⟩ := h.derived
      have hv : st.yylval = some v := hv
      rw [hv]
      refine ⟨_, rfl, ?_⟩
      obtain ⟨last', rfl, hlast⟩ : ∃ last', rest = [last'] ∧ max last 0 = max last' 0 := by
        cases hrest with
        | some _ he => exact ⟨_, rfl, he⟩
      rcases h3 with h3 | ⟨rfl, rfl⟩
      · -- A token of the grammar.
        obtain ⟨hpos, htoken⟩ := hname h3
        obtain rfl : last' = last := by omega
        refine .go (t := t') (S := t :: S)
          ⟨h.ok, rfl, h.yyss, ?_, ?_, h.room, h.size, hgood, ?_, nofun, ?_⟩ ?_
        · have := h.yyvs; simpa using this
        · have := h.yyls; simpa using this
        · rintro rfl
          obtain ⟨P', hP', hsyms⟩ := hgood.accept hc
          obtain ⟨Y, hrule, -, -⟩ := hn.start
          cases P' with
          | nil => have := (List.cons.inj hP').1; have := hc.final_lt; omega
          | cons f P' =>
            rw [hrule, ← (List.cons.inj hP').1] at hsyms
            have := (List.cons.inj hsyms).1
            omega
        · refine ⟨codes ++ [last'], [], w ++ [names X], rs, .none, by simpa using hreach,
            by simp [hcodes, htoken], ?_⟩
          have := hder.push (ss := []) (.token (names (d.symbol t')))
          rwa [hsym, List.append_nil] at this
        · left
          show 2 * μ s + 2 < load μ (some (max last' 0)) s
          rw [load, ite_eq_right (by omega)]; omega
      · -- The end of the input, which leads to the final state.
        refine .done rfl ?_ h.size ⟨codes, last', w, rs, hreach, by have := hend rfl; omega, hcodes, ?_⟩
        · show st.yyss.length < _
          have := h.room; have e := h.yyss
          show st.yyss.length < st.yystacksize
          rw [show st.yyss = _ from e, List.length_map]; exact this
        · obtain ⟨P', hP', hsyms⟩ := hgood.accept hc
          obtain ⟨Y, hrule, _, hstart⟩ := hn.start
          rw [hrule] at hsyms
          -- Under the final state are a state entered on the start symbol, and state 0.
          obtain ⟨f, u, rfl⟩ : ∃ f u, P' = [f, u] := by
            have := congrArg List.length hsyms
            match P' with
            | [f, u] => exact ⟨f, u, rfl⟩
            | [] | [_] | _ :: _ :: _ :: _ => simp at this
          simp only [List.map_cons, List.map_nil, List.cons.injEq] at hsyms
          simp only [List.cons_append, List.nil_append, List.cons.injEq] at hP'
          obtain ⟨rfl, rfl, rfl⟩ := hP'
          cases hder with
          | push h1 h2 =>
            cases h1
            rw [hsyms.2.1, hstart] at h2
            simpa using h2

/-- yybackup, from any state but the final one. -/
theorem yybackup_fine {st : St ν} {s : σ} {t : Nat} {S : List Nat}
    (h : Running d G token names c OK s₀ (t :: S) st s t S) :
    ∃ next, yybackup T c st s = some next ∧
      Fine d G start token names c OK μ s₀ (load μ st.yychar s, d.potential (t :: S)) next := by
  obtain ⟨b, hb, _, hb'⟩ := h.good.pact hc
  rw [← h.yystate] at hb
  unfold yybackup
  rw [hb]
  simp only [Option.bind_eq_bind, Option.bind_some]
  split
  · exact yydefault_fine hc hn ht h
  · next hne =>
    obtain ⟨_, hkey, hfacts⟩ := hb' hne
    split
    · next yychar hy =>
      -- The lookahead is there.
      obtain ⟨codes, rest, w, rs, hrest, hrest'⟩ := h.derived
      rw [hy] at hrest
      cases hrest with
      | some hl he =>
        have e : max yychar 0 = yychar := by omega
        have := yybackup'_fine (last := yychar) (st := st) (b := b) hc hn ht (by
          unfold YYerror at hl ⊢; omega) (by rw [e, ← hy]; exact h) hkey hfacts
        rwa [e, ← hy] at this
    · next hy =>
      obtain ⟨codes, rest, w, rs, hrest, hreach, hrest'⟩ := h.derived
      rw [hy] at hrest
      cases hrest
      obtain ⟨res, s', hlex, hok⟩ := ht.yylex s h.ok
      rw [hlex]
      cases res with
      | error e => exact ⟨_, rfl, .stop⟩
      | ok res =>
        obtain ⟨last, v, l⟩ := res
        obtain ⟨hok, hl, hμ⟩ := hok _ _ _ rfl
        obtain ⟨next, h1, h2⟩ := yybackup'_fine (last := last)
          (st := { st with yylval := some v, yylloc := l }) hc hn ht hl
          ⟨hok, h.yystate, h.yyss, h.yyvs, h.yyls, h.room, h.size, h.good, h.notFinal,
            fun _ => rfl, codes, [last], w, rs, .some hl rfl, by simpa using hreach.yylex hlex, hrest'⟩
          hkey hfacts
        -- One token less is left, whatever follows.
        have hlt : load μ (some (max last 0)) s' < load μ st.yychar s := by
          rw [hy]; unfold load; dsimp only
          split <;> omega
        refine ⟨next, h1, ?_⟩
        cases h2 with
        | stop => exact .stop
        | go h h' => exact .go h (.inl (by dsimp only at h' ⊢; omega))
        | done h h' h'' h3 => exact .done h h' h'' h3

/-- yynewstate and yysetstate, from any state but the final one. -/
theorem yysetstate_fine {st : St ν} {s : σ} {t : Nat} {S : List Nat}
    (h : Running d G token names c OK s₀ S st s t S) :
    ∃ next, yysetstate T c st s = some next ∧
      Fine d G start token names c OK μ s₀ (load μ st.yychar s, d.potential (t :: S)) next := by
  have ht' := h.good.lt hc t (by simp)
  have hst := h.yystate; have hroom := h.room; have hsize := h.size; have hns := hc.ns
  have hfin : st.yystate ≠ T.YYFINAL := by
    have := h.notFinal; rw [h.yystate, hc.final]; omega
  have hyyss : st.yystate :: st.yyss = (t :: S).map fun u : Nat => (u : Int) := by
    rw [h.yystate, h.yyss]; rfl
  have hlen : (st.yystate :: st.yyss).length = S.length + 1 := by rw [hyyss]; simp
  -- Whatever the size becomes.
  have key : ∀ k, S.length + 1 < k → k ≤ YYMAXDEPTH → Running d G token names c OK s₀ (t :: S)
      { st with yyss := st.yystate :: st.yyss, yystacksize := k } s t S := fun k h1 h2 =>
    ⟨h.ok, h.yystate, hyyss, h.yyvs, h.yyls, h1, h2, h.good, h.notFinal, h.yylval, h.derived⟩
  unfold yysetstate
  rw [ite_eq_right (by omega)]
  simp only [hlen]
  rw [ite_eq_right (by omega)]
  split
  · split
    · exact ⟨_, rfl, .stop⟩
    · unfold YYMAXDEPTH at *
      rw [ite_eq_right (by omega)]
      exact yybackup_fine hc hn ht (key _ (by omega) (by omega))
  · exact yybackup_fine hc hn ht (key _ (by omega) hsize)

/-! ### The whole run -/

omit hn ht in
/-- In the final state, `yyparse` returns, unless the stack is as large as it may be. -/
theorem run_final {st : St ν} {s : σ} (h : st.yystate = d.final)
    (hroom : st.yyss.length < st.yystacksize) (hsize : st.yystacksize ≤ YYMAXDEPTH) :
    ∃ result, run T c st s = some (result, s) := by
  have hfin : st.yystate = T.YYFINAL := by rw [h, hc.final]
  have := hc.final_lt; have := hc.ns
  suffices ∃ result, yysetstate T c st s = some (.stop result s) by
    obtain ⟨result, h⟩ := this
    exact ⟨result, by rw [run.eq_def, h]; rfl⟩
  unfold yysetstate
  rw [ite_eq_right (by omega)]
  simp only [List.length_cons]
  rw [ite_eq_right (by omega)]
  split
  · split
    · exact ⟨_, rfl⟩
    · unfold YYMAXDEPTH at *
      rw [ite_eq_right (by omega)]
      exact ⟨_, rfl⟩
  · exact ⟨_, rfl⟩

theorem run_fine : ∀ {st : St ν} {s : σ} {t : Nat} {S : List Nat},
    Running d G token names c OK s₀ S st s t S →
    ∃ result s', run T c st s = some (result, s') ∧
      (result = .ok () → Accepted c G start token s₀ s') := by
  intro st s t S h
  obtain ⟨next, h1, h2⟩ := yysetstate_fine hc hn ht h
  cases h2 with
  | @stop e s' => exact ⟨.error e, s', by rw [run.eq_def, h1]; rfl, nofun⟩
  | @go st' s' t' S' h hlt =>
    obtain ⟨result, s', h3, h4⟩ := run_fine h
    exact ⟨result, s', by rw [run.eq_def, h1]; exact h3, h4⟩
  | @done st' s' h hroom hsize h' =>
    obtain ⟨result, h3⟩ := run_final (c := c) (s := s') hc h hroom hsize
    exact ⟨result, s', by rw [run.eq_def, h1]; exact h3, fun _ => h'⟩
termination_by st s t S => (load μ st.yychar s, d.potential (t :: S))
decreasing_by
  rcases hlt with h | ⟨h, h'⟩
  · exact .left _ _ h
  · rw [h]; exact .right _ h'

/-- `yyparse` on the tables `T`, whose certificate is `d`. It does nothing that C leaves undefined,
and it ends: the specification gives a result. If the result is that it accepts, the tokens before
the end of the input are derived from the start symbol, and the actions that ran are those of the
rules of the derivation, from left to right and each after those of its children. -/
theorem yyparse_fine (s : σ) (hs : OK s) :
    ∃ result s', yyparse T c s = some (result, s') ∧
      (result = .ok () → Accepted c G start token s s') := by
  refine run_fine (t := 0) (S := []) hc hn ht ⟨hs, rfl, rfl, rfl, rfl, by show 0 < 200; omega,
    by show 200 ≤ 10000; omega, Data.Good.start hc, ?_, nofun, [], [], [], [], .none, .start, rfl, .base 0⟩
  have := hc.final_lt; omega

end
end
end Yacc
