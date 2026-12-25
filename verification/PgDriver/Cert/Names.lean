/-
The certificate's numbers of the symbols, and the names that the grammar has for them.
-/
import PgDriver.Cert.Sound
import PgDriver.Bison.Grammar
open Lean Elab Command

namespace Cert

/-- `kernel_rfl name : a = b` is the theorem that `a` and `b` compute to the same, which only the
kernel is asked. -/
elab "kernel_rfl " name:ident " : " t:term : command => do
  let ns ← getCurrNamespace
  liftTermElabM do
    let t ← Term.elabType t
    Term.synthesizeSyntheticMVarsNoPostponing
    let t ← instantiateMVars t
    let some (_, a, _) := t.eq? | throwError "not an equation"
    addDecl (.thmDecl {
      name := ns ++ name.getId, levelParams := [], type := t, value := ← Meta.mkEqRefl a })

/-- `names` gives the names of `d`'s symbols: `d.rules` are the rules `G`, with rule `r` at index
`r - 2` because Bison's rule 1 is its own, and `token` names the tokens by their codes. -/
structure Named (d : Data) (T : Yacc.Tables) (G : List Bison.Rule) (start : String)
    (token : Int → Option String) (names : Nat → String) : Prop where
  rules : ∀ r, 2 ≤ r → r ≤ d.nr →
    G[r - 2]? = some ⟨names (d.rules.get r).1, ((d.rules.get r).2.map names).reverse⟩
  start : ∃ X, d.rules.get 1 = (d.nt, [0, X]) ∧ d.nt ≤ X ∧ names X = start
  /-- Each code has a kind. Kind 1 is that of Bison's own token `error`, and kind 2 that of the
  characters that the grammar does not have. -/
  tokens : ∀ c : Int, ∃ X : Nat, Yacc.YYTRANSLATE T c = some (X : Int) ∧ X < d.nt ∧
    (X ≠ 1 → X ≠ 2 → token c = some (names X) ∧ (X = 0 → c = 0))

/-! ### Programs for the kernel -/

section
variable (names : Tree String) (token : Int → Option String)

/-- The `n` rules from `r` on, by name. -/
noncomputable def rulesFrom (rules : Tree (Nat × List Nat)) (n : Nat) : Nat → List Bison.Rule :=
  Nat.rec (motive := fun _ => Nat → List Bison.Rule) (fun _ => [])
    (fun _ ih r => ⟨names.get (rules.get r).1, ((rules.get r).2.map names.get).reverse⟩ ::
      ih (Nat.succ r)) n

theorem rulesFrom_get (rules : Tree (Nat × List Nat)) (n : Nat) : ∀ r i, i < n →
    (rulesFrom names rules n r)[i]? =
      some ⟨names.get (rules.get (r + i)).1, ((rules.get (r + i)).2.map names.get).reverse⟩ := by
  induction n with
  | zero => intro r i h; omega
  | succ n ih =>
    intro r i h
    cases i with
    | zero => rfl
    | succ i =>
      show (rulesFrom names rules n (r + 1))[i]? = _
      rw [ih _ _ (by omega), show r + 1 + i = r + (i + 1) by omega]

/-- `name`, unless the kind is 1 or 2. -/
noncomputable def ofKind (kind : Nat) (name : Option String) : Option String :=
  sel (Nat.beq kind 1) none (sel (Nat.beq kind 2) none name)

/-- The names of the tokens with the codes from `c` on, by their kinds and by their codes. -/
noncomputable def kindNames (kinds n : Nat) : Nat → List (Option String) :=
  Nat.rec (motive := fun _ => Nat → List (Option String)) (fun _ => [])
    (fun _ ih c => ofKind (digit 16 kinds c) (some (names.get (digit 16 kinds c))) ::
      ih (Nat.succ c)) n
noncomputable def codeNames (kinds n : Nat) : Nat → List (Option String) :=
  Nat.rec (motive := fun _ => Nat → List (Option String)) (fun _ => [])
    (fun _ ih c => ofKind (digit 16 kinds c) (token c) :: ih (Nat.succ c)) n

/-- The kinds are those of tokens, and only code 0 has kind 0. -/
noncomputable def kindsOk (nt kinds n : Nat) : Nat → Bool :=
  Nat.rec (motive := fun _ => Nat → Bool) (fun _ => true)
    (fun _ ih c => sel (Nat.ble (Nat.succ (digit 16 kinds c)) nt)
      (sel (sel (Nat.beq (digit 16 kinds c) 0) (Nat.beq c 0) true) (ih (Nat.succ c)) false) false) n

theorem kindNames_get (kinds n : Nat) : ∀ c i, i < n → (kindNames names kinds n c)[i]? =
    some (ofKind (digit 16 kinds (c + i)) (some (names.get (digit 16 kinds (c + i))))) := by
  induction n with
  | zero => intro c i h; omega
  | succ n ih =>
    intro c i h
    cases i with
    | zero => rfl
    | succ i =>
      show (kindNames names kinds n (c + 1))[i]? = _
      rw [ih _ _ (by omega), show c + 1 + i = c + (i + 1) by omega]

theorem codeNames_get (kinds n : Nat) : ∀ c i, i < n → (codeNames token kinds n c)[i]? =
    some (ofKind (digit 16 kinds (c + i)) (token ((c + i : Nat) : Int))) := by
  induction n with
  | zero => intro c i h; omega
  | succ n ih =>
    intro c i h
    cases i with
    | zero => rfl
    | succ i =>
      show (codeNames token kinds n (c + 1))[i]? = _
      rw [ih _ _ (by omega), show c + 1 + i = c + (i + 1) by omega]

theorem ofKind_of {k : Nat} {name : Option String} (h1 : k ≠ 1) (h2 : k ≠ 2) :
    ofKind k name = name := by
  rw [ofKind, sel_neg (by rwa [beq_iff]), sel_neg (by rwa [beq_iff])]

theorem kindsOk_spec {nt kinds : Nat} (n : Nat) : ∀ c i, i < n → kindsOk nt kinds n c = true →
    digit 16 kinds (c + i) < nt ∧ (digit 16 kinds (c + i) = 0 → c + i = 0) := by
  induction n with
  | zero => intro c i h; omega
  | succ n ih =>
    intro c i h hk
    obtain ⟨h1, hk⟩ := sel_and.mp hk
    obtain ⟨h2, hk⟩ := sel_and.mp hk
    cases i with
    | zero =>
      refine ⟨ble_iff.mp h1, fun h0 => ?_⟩
      rw [Nat.add_zero] at h0
      rw [sel_pos (by rwa [beq_iff])] at h2
      exact beq_iff.mp h2
    | succ i =>
      have := ih (Nat.succ c) i (by omega) hk
      rwa [show Nat.succ c + i = c + (i + 1) by omega] at this

end

/-- What the kernel is asked, for the tables `T`. The first `m` codes are looked up, and those from
`m` on are of the tokens `declared`. -/
theorem Named.of {d : Data} {T : Yacc.Tables} {G : List Bison.Rule} {start : String}
    {token : Int → Option String} {names : Tree String} {n m k : Nat} {declared : List String}
    (hn : d.nr = n + 1) (hrules : rulesFrom names d.rules n 2 = G)
    (hstart : ∃ X, d.rules.get 1 = (d.nt, [0, X]) ∧ d.nt ≤ X ∧ names.get X = start)
    (hT : Shape T.yytranslate (m + k) 16 0) (hu : T.YYMAXUTOK + 1 = (m + k : Nat)) (h2 : 2 < d.nt)
    (hfirst : kindNames names T.yytranslate.packed m 0 = codeNames token T.yytranslate.packed m 0)
    (hrest : kindNames names T.yytranslate.packed k m = declared.map some)
    (htoken : ∀ i : Nat, token ((m + i : Nat) : Int) = declared[i]?)
    (hkinds : kindsOk d.nt T.yytranslate.packed (m + k) 0 = true) :
    Named d T G start token names.get where
  rules r h2 hr := by
    rw [← hrules, rulesFrom_get _ _ _ _ _ (by omega), show 2 + (r - 2) = r by omega]
  start := hstart
  tokens c := by
    unfold Yacc.YYTRANSLATE
    by_cases hc : 0 ≤ c ∧ c ≤ T.YYMAXUTOK
    · rw [ite_eq_left hc]
      obtain ⟨c, rfl⟩ := Int.eq_ofNat_of_zero_le hc.1
      have hc : c < m + k := by omega
      obtain ⟨k1, k2⟩ := kindsOk_spec _ 0 c hc hkinds
      rw [Nat.zero_add] at k1 k2
      refine ⟨_, by rw [hT.get hc]; simp, k1, fun hne hne' => ⟨?_, fun h0 => by rw [k2 h0]; rfl⟩⟩
      by_cases hm : c < m
      · have h := kindNames_get names T.yytranslate.packed m 0 c hm
        rw [hfirst, codeNames_get _ _ _ _ _ hm, Nat.zero_add, ofKind_of hne hne',
          ofKind_of hne hne'] at h
        exact Option.some.inj h
      · have h := kindNames_get names T.yytranslate.packed k m (c - m) (by omega)
        rw [hrest, show m + (c - m) = c by omega, ofKind_of hne hne', List.getElem?_map] at h
        have ht := htoken (c - m)
        rw [show m + (c - m) = c by omega] at ht
        rw [ht]
        cases hd : declared[c - m]? with
        | none => rw [hd] at h; cases h
        | some a => rw [hd] at h; exact Option.some.inj h
    · rw [ite_eq_right hc]
      exact ⟨2, rfl, h2, fun _ h => absurd rfl h⟩

end Cert
