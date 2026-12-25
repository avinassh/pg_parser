/-
What the checks of Cert/Check.lean say about the automaton of the tables.

`Good d S` holds for the stacks of states `S`, with the top first, that the automaton can have as
far as the checks know. State 0 alone is one, and each step leads from one to another:

* `Good.shift`: a token's entry of `yytable` is an error, a shift that gives a good stack, or a
  reduction that the state allows;
* `Good.default`: so is an entry of `yydefact`;
* `Good.reduce`: a reduction that the state allows finds the rule's right-hand side on the stack
  and a state below it; `Yacc.goto` gives a state, the stack with it is good, and its
  potential is less;
* `Good.accept`: in the final state, the stack has the start symbol and the end of the input.
-/
import PgDriver.Cert.Lemmas
import PgDriver.Spec.Yyparse
open Bison

namespace Cert

/-- `t` has `size` entries of `width` bits. -/
structure Shape (t : Table) (size width bias : Nat) : Prop where
  size : t.size = size
  width : t.width = width
  bias : t.bias = bias

theorem Shape.get {t : Table} {n w b : Nat} (h : Shape t n w b) {i : Nat} (hi : i < n) :
    t.get? i = some ((digit w t.packed i : Int) - b) := by
  obtain ⟨rfl, rfl, rfl⟩ := h
  have : 0 ≤ (i : Int) ∧ (i : Int) < t.size := ⟨by omega, by omega⟩
  rw [Table.get?, ite_eq_left this]; rfl

/-- `d` passes the checks for the tables `T`. -/
structure Checked (d : Data) (T : Yacc.Tables) : Prop where
  final : T.YYFINAL = d.final
  last : T.YYLAST = d.last
  nt : T.YYNTOKENS = d.nt
  ns : T.YYNSTATES = d.ns
  pactNinf : T.YYPACT_NINF = (d.pactNinf : Int) - 2147483648
  tableNinf : T.YYTABLE_NINF = (d.tableNinf : Int) - 32768
  yypact : Shape T.yypact d.ns 32 2147483648
  yydefact : Shape T.yydefact d.ns 16 0
  yypgoto : Shape T.yypgoto d.nn 16 32768
  yypgoto_eq : T.yypgoto.packed = d.yypgoto
  yydefgoto : Shape T.yydefgoto d.nn 16 0
  yydefgoto_eq : T.yydefgoto.packed = d.yydefgoto
  yytable : Shape T.yytable (d.last + 1) 16 32768
  yycheck : Shape T.yycheck (d.last + 1) 16 32768
  yyr1 : Shape T.yyr1 (d.nr + 1) 16 0
  yyr2 : Shape T.yyr2 (d.nr + 1) 8 0
  tableNinf_le : d.tableNinf ≤ 32768
  symbols_le : d.nt + d.nn ≤ 2048
  ns_le : d.ns ≤ 2 ^ 13
  nr_pos : 1 ≤ d.nr
  nr_lt : d.nr < 2 ^ 12
  last_lt : d.last < 2 ^ 17
  final_lt : 0 < d.final ∧ d.final < d.ns
  nn_pos : 1 < d.nn
  accept : (d.rules.get 1).1 = d.nt
  entries : halves 1024 1024 d.entriesOk 11 0 T.yycheck.packed T.yytable.packed = true
  states : halves 32 16 d.stateOk 13 0 T.yypact.packed T.yydefact.packed = true
  rules : halves 16 8 d.ruleOk 12 0 T.yyr1.packed T.yyr2.packed = true

namespace Data
variable (d : Data)

/-- The facts `F` hold of the stack `S`. -/
def Holds (S : List Nat) (F : Nat) : Prop :=
  ∀ j b, b < d.width → F.testBit (d.width * j + b) = true →
    ∃ s, S[j]? = some s ∧ (d.own s).testBit b = true

/-- The stacks of states that the automaton can have: state 0 is at the bottom and nowhere else, and
the facts of each state hold of the stack from that state down. -/
inductive Good : List Nat → Prop
  | base : d.Holds [0] (d.own 0) → Good [0]
  | push {t u : Nat} {S : List Nat} : t ≠ 0 → t < d.ns → d.Holds (t :: u :: S) (d.own t) →
      Good (u :: S) → Good (t :: u :: S)

/-- What a symbol on the stack adds to the potential, if the state below it is `u`. -/
def share (u X : Nat) : Nat :=
  if d.R ≤ d.weight X then d.weight X else d.weight X * d.bnd u

noncomputable def shares : List Nat → Nat
  | t :: u :: S => d.share u (d.symbol t) + shares (u :: S)
  | _ => 0

/-- The potential of a stack of states. -/
noncomputable def potential (S : List Nat) : Nat := d.R * d.bnd (S.headD 0) + d.shares S

variable {d}

/-! ### Facts -/

theorem width_pos : 0 < d.width := by show 0 < d.nn + 22; omega

theorem Holds.mono {S : List Nat} {F G : Nat} (h : d.Holds S G) (hs : subset F G = true) :
    d.Holds S F :=
  fun j b hb hf => h j b hb (subset_iff.mp hs _ hf)

/-- The facts of `t`, once it is above a stack of which the ones about the places below it hold. -/
theorem Holds.push {S : List Nat} {t : Nat} (h : d.Holds S (d.below t)) :
    d.Holds (t :: S) (d.own t) := by
  intro j b hb hf
  cases j with
  | zero => exact ⟨t, rfl, by simpa using hf⟩
  | succ j =>
    have := h j b hb (by
      show ((d.own t) >>> d.width).testBit _ = true
      rw [Nat.testBit_shiftRight]
      rwa [Nat.mul_succ, Nat.add_comm (d.width * j), Nat.add_assoc] at hf)
    simpa using this

theorem Good.holds {s : Nat} {S : List Nat} (h : d.Good (s :: S)) : d.Holds (s :: S) (d.own s) := by
  cases h <;> assumption

theorem Good.tail {t u : Nat} {S : List Nat} (h : d.Good (t :: u :: S)) : d.Good (u :: S) := by
  cases h; assumption

theorem Good.drop {P : List Nat} {u : Nat} {U : List Nat} (h : d.Good (P ++ u :: U)) :
    d.Good (u :: U) := by
  induction P with
  | nil => exact h
  | cons s P ih =>
    refine ih ?_
    cases P with
    | nil => exact h.tail
    | cons _ _ => exact h.tail

theorem Good.lt {T : Yacc.Tables} (c : Checked d T) {S : List Nat} (h : d.Good S) :
    ∀ s ∈ S, s < d.ns := by
  induction h with
  | base _ => intro s hs; obtain rfl : s = 0 := by simpa using hs
              have := c.final_lt; omega
  | push _ hl _ _ ih =>
    intro s hs
    rcases List.mem_cons.mp hs with rfl | hs
    · exact hl
    · exact ih s hs

/-! ### Symbols -/

theorem code_eq (X : Nat) : code X = 2 ^ 11 * (2047 - X) + X := by
  show X + 2048 * (2047 - X) = _; omega

theorem testBit_code {X : Nat} (hX : X < 2048) (b : Nat) :
    (code X).testBit b = if b < 11 then X.testBit b else (decide (b - 11 < 11) && !X.testBit (b - 11)) := by
  rw [code_eq, Nat.testBit_two_pow_mul_add _ (by omega), show 2047 - X = 2 ^ 11 - (X + 1) by omega,
    Nat.testBit_two_pow_sub_succ (by omega)]

/-- A set with the bits of the symbol `X` in the bits of the symbol `Y`. -/
theorem code_inj {X Y : Nat} (hX : X < 2048) (hY : Y < 2048)
    (h : ∀ b, (code X).testBit b = true → (code Y).testBit b = true) : X = Y := by
  apply Nat.eq_of_testBit_eq; intro b
  by_cases hb : b < 11
  · have h1 := h b; have h2 := h (b + 11)
    rw [testBit_code hX, testBit_code hY] at h1 h2
    simp only [hb, ite_true] at h1
    simp only [show ¬ b + 11 < 11 by omega, ite_false, Nat.add_sub_cancel, hb, decide_true,
      Bool.true_and, Bool.not_eq_true'] at h2
    cases hx : X.testBit b <;> cases hy : Y.testBit b <;> simp_all
  · rw [Nat.testBit_lt_two_pow (Nat.lt_of_lt_of_le hX (by
        rw [show 2048 = 2 ^ 11 from rfl]; exact Nat.pow_le_pow_right (by omega) (by omega))),
      Nat.testBit_lt_two_pow (Nat.lt_of_lt_of_le hY (by
        rw [show 2048 = 2 ^ 11 from rfl]; exact Nat.pow_le_pow_right (by omega) (by omega)))]

theorem code_ne_zero {X : Nat} : code X ≠ 0 := by rw [code_eq]; omega

/-- The bits of the symbol `X` are in the facts of `s`. -/
def Entered (d : Data) (s X : Nat) : Prop :=
  ∀ b, (code X).testBit b = true → (d.own s).testBit (d.nn + b) = true

section
variable {T : Yacc.Tables} (c : Checked d T)
include c

/-! ### The checks of one state -/

theorem state_ok {s : Nat} (hs : s < d.ns) :
    d.symbolOk s = true ∧ d.rowOk (digit 32 T.yypact.packed s) s = true ∧
    d.defaultOk (digit 16 T.yydefact.packed s) s = true ∧ d.R * d.bnd s < d.M ∧
    d.gotosOk s d.nn (d.gotos.get s) (d.own s &&& (2 ^ d.nn - 2)) = true := by
  have h := halves_spec _ _ _ _ _ _ _ c.states s (Nat.lt_of_lt_of_le hs c.ns_le)
  rw [Nat.zero_add] at h
  rw [stateOk, force_eq, stateOk₁, sel_neg (by rw [ble_iff]; omega)] at h
  obtain ⟨h1, h⟩ := sel_and.mp h
  obtain ⟨h2, h⟩ := sel_and.mp h
  obtain ⟨h3, h⟩ := sel_and.mp h
  obtain ⟨h4, h⟩ := sel_and.mp h
  exact ⟨h1, h2, h3, ble_iff.mp h4, h⟩

omit c in
theorem symbolBits_eq (s b : Nat) (hb : b < 22) :
    (d.symbolBits s).testBit b = (d.own s).testBit (d.nn + b) := by
  show (((d.own s) >>> d.nn) % 2 ^ 22).testBit b = _
  rw [Nat.testBit_mod_two_pow, Nat.testBit_shiftRight]; simp [hb]

omit c in
theorem symbol_lt (s : Nat) : d.symbol s < 2048 := Nat.mod_lt _ (by omega)

/-- A state with the bits of a symbol is not state 0, and is entered on that symbol. -/
theorem Entered.symbol {s X : Nat} (h : Entered d s X) (hs : s < d.ns) (hX : X < 2048) :
    s ≠ 0 ∧ d.symbol s = X := by
  have hok := (state_ok c hs).1
  have bit_lt : ∀ b, (code X).testBit b = true → b < 22 := by
    intro b hb
    apply Decidable.byContradiction; intro hn
    rw [testBit_code hX, ite_eq_right (by omega)] at hb
    simp only [Bool.and_eq_true, decide_eq_true_eq] at hb; omega
  have h0 : s ≠ 0 := by
    rintro rfl
    rw [symbolOk, sel_pos (by rw [beq_iff]), beq_iff] at hok
    have hz : (d.own 0) >>> d.nn = 0 := hok
    obtain ⟨b, hb⟩ := Nat.exists_testBit_of_ne_zero (code_ne_zero (X := X))
    have := h b hb
    rw [← Nat.testBit_shiftRight, hz, Nat.zero_testBit] at this
    exact absurd this (by decide)
  refine ⟨h0, ?_⟩
  rw [symbolOk, sel_neg (by rwa [beq_iff])] at hok
  have hbits : d.symbolBits s = code (d.symbol s) := beq_iff.mp (sel_and.mp hok).2
  refine (code_inj hX (symbol_lt s) fun b hb => ?_).symm
  rw [← hbits, symbolBits_eq s b (bit_lt b hb)]
  exact h b hb

/-- Only state 0 has the fact of state 0. -/
theorem eq_zero_of_accept {s : Nat} (hs : s < d.ns) (h : (d.own s).testBit 0 = true) : s = 0 := by
  apply Decidable.byContradiction; intro h0
  have hok := (state_ok c hs).1
  rw [symbolOk, sel_neg (by rwa [beq_iff])] at hok
  have : d.own s % 2 = 0 := beq_iff.mp (sel_and.mp hok).1
  rw [Nat.testBit_zero] at h
  simp only [decide_eq_true_eq] at h; omega

/-! ### Entries of the tables -/

theorem cells {i : Nat} (hi : i ≤ d.last) :
    d.entryOk i (digit 16 T.yycheck.packed i) (digit 16 T.yytable.packed i) = true ∧
    d.check i = digit 16 T.yycheck.packed i ∧ d.table i = digit 16 T.yytable.packed i := by
  have hl := c.last_lt
  have h := halves_spec _ _ _ _ _ _ _ c.entries (i / 64) (by omega)
  rw [Nat.zero_add, entriesOk, sel_pos (by
    rw [ble_iff]; exact Nat.div_le_div_right hi)] at h
  obtain ⟨h1, h2⟩ := sel_and.mp h
  have h1 : d.entries.get (i / 64) = digit 1024 T.yycheck.packed (i / 64) |||
      (digit 1024 T.yytable.packed (i / 64) <<< 1024) := beq_iff.mp h1
  have e : 64 * (i / 64) + i % 64 = i := Nat.div_add_mod i 64
  have hm : i % 64 < 64 := Nat.mod_lt _ (by omega)
  have ec (x : Nat) : digit 16 (digit 1024 x (i / 64)) (i % 64) = digit 16 x i := by
    have := digit_digit 16 x 64 (i / 64) (i % 64) hm
    rwa [e] at this
  refine ⟨?_, ?_, ?_⟩
  · have := scan_spec _ _ _ _ _ _ h2 (i % 64) hm
    rw [ec, ec] at this
    rwa [show Nat.mul 64 (i / 64) + i % 64 = i from e] at this
  · show digit 16 (d.entries.get (i / 64)) (i % 64) = _
    rw [h1, ← ec]
    apply Nat.eq_of_testBit_eq; intro b
    simp only [testBit_digit, Nat.testBit_or, Nat.testBit_shiftLeft]
    by_cases hb : b < 16
    · simp [show ¬ 1024 ≤ 16 * (i % 64) + b by omega]
    · simp [hb]
  · show digit 16 (d.entries.get (i / 64)) (64 + i % 64) = _
    rw [h1, ← ec]
    apply Nat.eq_of_testBit_eq; intro b
    simp only [testBit_digit, Nat.testBit_or, Nat.testBit_shiftLeft]
    by_cases hb : b < 16
    · simp [show ¬ 16 * (64 + i % 64) + b < 1024 by omega, show 1024 ≤ 16 * (64 + i % 64) + b by omega,
        show 16 * (64 + i % 64) + b - 1024 = 16 * (i % 64) + b by omega]
    · simp [hb]

/-- `Yacc.entry`, in the numbers of the checks. -/
theorem entry_eq (i : Int) (x : Nat) :
    Yacc.entry T i x = some none ∨
    ∃ n : Nat, i = n ∧ n ≤ d.last ∧ digit 16 T.yycheck.packed n = x + 32768 ∧
      Yacc.entry T i x = some (some ((digit 16 T.yytable.packed n : Int) - 32768)) := by
  unfold Yacc.entry
  rw [c.last]
  by_cases hi : 0 ≤ i ∧ i ≤ d.last
  · obtain ⟨n, rfl⟩ := Int.eq_ofNat_of_zero_le hi.1
    have hn : n ≤ d.last := by omega
    rw [ite_eq_left hi, c.yycheck.get (by omega), c.yytable.get (by omega)]
    simp only [Option.bind_eq_bind, Option.bind_some]
    by_cases hc : (digit 16 T.yycheck.packed n : Int) - (32768 : Nat) = x
    · right
      refine ⟨n, rfl, hn, by omega, ?_⟩
      rw [ite_eq_left hc]; rfl
    · left; rw [ite_eq_right hc]
  · left; rw [ite_eq_right hi]

/-! ### Rules -/

omit c in
theorem symbolsOk_spec : ∀ rhs : List Nat, symbolsOk rhs = true → ∀ X ∈ rhs, X < 2048
  | [], _ => by simp
  | Y :: rhs, h => by
    obtain ⟨h1, h2⟩ := sel_and.mp h
    intro X hX
    rcases List.mem_cons.mp hX with rfl | hX
    · exact ble_iff.mp h1
    · exact symbolsOk_spec rhs h2 X hX

/-- What the tables have for rule `r`. -/
theorem rule_ok {r : Nat} (h0 : r ≠ 0) (hr : r ≤ d.nr) :
    ∃ lhs rhs, d.rules.get r = (lhs, rhs) ∧ (∀ X ∈ rhs, X < 2048) ∧ T.yyr1.get? r = some (lhs : Int) ∧
      T.yyr2.get? r = some (rhs.length : Int) ∧ d.nt ≤ lhs ∧ lhs < d.nt + d.nn ∧
      d.needs.get r = d.needsOf (lhs - d.nt) rhs ∧
      (r ≠ 1 → d.nt < lhs ∧ d.weightOk lhs rhs = true) := by
  have hn := c.nr_lt
  have h := halves_spec _ _ _ _ _ _ _ c.rules r (by omega)
  rw [Nat.zero_add, ruleOk, sel_neg (by rwa [beq_iff]), sel_pos (by rwa [ble_iff])] at h
  obtain ⟨h0, h⟩ := sel_and.mp h
  obtain ⟨h1, h⟩ := sel_and.mp h
  obtain ⟨h2, h⟩ := sel_and.mp h
  obtain ⟨h3, h⟩ := sel_and.mp h
  obtain ⟨h4, h⟩ := sel_and.mp h
  obtain ⟨h5, h⟩ := sel_and.mp h
  have h1 := beq_iff.mp h1
  have h2 := beq_iff.mp h2
  refine ⟨(d.rules.get r).1, (d.rules.get r).2, rfl, symbolsOk_spec _ h0, ?_, ?_, h1 ▸ ble_iff.mp h3, h1 ▸ ble_iff.mp h4,
    h1 ▸ beq_iff.mp h5, fun hr1 => ?_⟩
  · rw [c.yyr1.get (by omega), h1]; simp
  · rw [c.yyr2.get (by omega), h2]; simp
  · rw [sel_neg (by rwa [beq_iff])] at h
    obtain ⟨h6, h7⟩ := sel_and.mp h
    exact ⟨h1 ▸ ble_iff.mp h6, h1 ▸ h7⟩

omit c in
theorem gotosOk_spec (s n : Nat) : ∀ g m, d.gotosOk s n g m = true →
    ∀ A, m.testBit A = true → d.gotoOk s A = true := by
  induction n with
  | zero => intro g m h; exact absurd h (by simp [gotosOk])
  | succ n ih =>
    intro g m h A hA
    cases g with
    | zero =>
      have : m = 0 := beq_iff.mp h
      rw [this, Nat.zero_testBit] at hA; exact absurd hA (by decide)
    | succ g =>
      have h : force (Nat.mod (Nat.succ g) 1024) (d.gotosStep s (Nat.succ g) m (d.gotosOk s n)) = true := h
      rw [force_eq] at h
      obtain ⟨h1, h2⟩ := sel_and.mp h
      by_cases hA' : Nat.mod (Nat.succ g) 1024 = A
      · rwa [hA'] at h1
      · refine ih _ _ h2 A ?_
        show (m ^^^ 2 ^ _).testBit A = true
        rw [Nat.testBit_xor, hA, Nat.testBit_two_pow_of_ne hA']; rfl

/-- The transition of `s` on the nonterminal `A`, if its facts say that there is one. -/
theorem goto_ok {s A : Nat} (hs : s < d.ns) (hA : A < d.nn) (hA0 : A ≠ 0)
    (h : (d.own s).testBit A = true) : d.edgeOk s (d.nt + A) (d.goto s A) = true := by
  have hg := (state_ok c hs).2.2.2.2
  have := gotosOk_spec s _ _ _ hg A (by
    rw [Nat.testBit_and, h, show 2 ^ d.nn - 2 = 2 ^ d.nn - (1 + 1) by rfl,
      Nat.testBit_two_pow_sub_succ (Nat.one_lt_two_pow (by have := c.nn_pos; omega))]
    simp only [hA, decide_true, Bool.true_and, Bool.not_eq_true']
    exact Nat.testBit_lt_two_pow (Nat.one_lt_two_pow hA0))
  rwa [gotoOk, force_eq] at this

theorem goto_eq {r lhs u : Nat} (h1 : T.yyr1.get? r = some (lhs : Int)) (hl : d.nt ≤ lhs)
    (hl' : lhs < d.nt + d.nn) (hu : u < d.ns) (ht : 1 ≤ d.goto u (lhs - d.nt)) :
    Yacc.goto T r u = some (d.goto u (lhs - d.nt) : Int) := by
  have hla := c.last_lt; have hns := c.ns_le
  have hA : lhs - d.nt < d.nn := by omega
  have hpg := digit_lt 16 T.yypgoto.packed (lhs - d.nt)
  unfold Yacc.goto
  rw [h1, c.nt]
  simp only [Option.bind_eq_bind, Option.bind_some]
  rw [show (lhs : Int) - d.nt = ((lhs - d.nt : Nat) : Int) by omega, c.yypgoto.get hA,
    c.yydefgoto.get hA]
  simp only [Option.bind_some]
  -- The index, as the checks compute it.
  generalize hi : ((digit 16 T.yypgoto.packed (lhs - d.nt) : Int) - (32768 : Nat) + u) = i
  have hj : d.goto u (lhs - d.nt) = d.goto₁ u (lhs - d.nt)
      ((digit 16 T.yypgoto.packed (lhs - d.nt) + u + 1015808) % 1048576) := by
    rw [c.yypgoto_eq]; rfl
  generalize hj' : (digit 16 T.yypgoto.packed (lhs - d.nt) + u + 1015808) % 1048576 = j at hj
  have hij : (0 ≤ i ∧ i ≤ d.last) ↔ j ≤ d.last := by omega
  have hij' : j ≤ d.last → i = j := by omega
  rcases entry_eq c i u with h0 | ⟨n, hn, hle, hc, he⟩
  · -- The default.
    rw [h0]
    simp only [Option.bind_some]
    have : d.goto u (lhs - d.nt) = digit 16 T.yydefgoto.packed (lhs - d.nt) := by
      rw [hj, goto₁, c.yydefgoto_eq]
      by_cases hle : j ≤ d.last
      · rw [sel_pos (by rwa [ble_iff]), goto₂, sel_neg]
        rw [beq_iff]
        intro hck
        unfold Yacc.entry at h0
        rw [c.last, ite_eq_left (hij.mpr hle), hij' hle, c.yycheck.get (by omega),
          c.yytable.get (by omega)] at h0
        rw [(cells c hle).2.1] at hck
        have hck : digit 16 T.yycheck.packed j = 32768 + u := hck
        rw [hck] at h0
        simp only [Option.bind_eq_bind, Option.bind_some] at h0
        rw [ite_eq_left (by omega)] at h0
        cases h0
      · rw [sel_neg (by rwa [ble_iff])]
    rw [this]; simp
  · -- An entry.
    rw [he]
    simp only [Option.bind_some]
    have hjn : j = n := by omega
    have : d.goto u (lhs - d.nt) = digit 16 T.yytable.packed n - 32768 := by
      rw [hj, goto₁, sel_pos (by rw [ble_iff]; omega), goto₂, sel_pos (by
        rw [beq_iff, hjn, (cells c hle).2.1, hc]; exact Nat.add_comm _ _), hjn, (cells c hle).2.2]
      rfl
    rw [this] at ht ⊢
    exact congrArg some (by omega)

/-! ### Popping a right-hand side -/

theorem Holds.pop {A : Nat} (hA : A < d.nn) : ∀ {rhs S : List Nat}, (∀ X ∈ rhs, X < 2048) →
    (∀ s ∈ S, s < d.ns) → d.Holds S (d.needsOf A rhs) →
    ∃ P u U, S = P ++ u :: U ∧ P.map d.symbol = rhs ∧ (∀ s ∈ P, s ≠ 0) ∧
      (d.own u).testBit A = true := by
  have hw : d.width = d.nn + 22 := rfl
  intro rhs
  induction rhs with
  | nil =>
    intro S _ _ h
    obtain ⟨u, hu, hb⟩ := h 0 A (by omega) (by
      show (2 ^ A).testBit _ = true
      rw [Nat.mul_zero, Nat.zero_add]; exact Nat.testBit_two_pow_self)
    cases S with
    | nil => simp at hu
    | cons v U =>
      obtain rfl : v = u := by simpa using hu
      exact ⟨[], v, U, rfl, rfl, by simp, hb⟩
  | cons X rhs ih =>
    intro S hX hS h
    have hor : d.needsOf A (X :: rhs) = (code X <<< d.nn) ||| (d.needsOf A rhs <<< d.width) := rfl
    have hX' : X < 2048 := hX X (by simp)
    have bit_lt : ∀ b, (code X).testBit b = true → b < 22 := by
      intro b hb
      apply Decidable.byContradiction; intro hn
      rw [testBit_code hX', ite_eq_right (by omega)] at hb
      simp only [Bool.and_eq_true, decide_eq_true_eq] at hb; omega
    have bit : ∀ b, (code X).testBit b = true →
        ∃ s, S[0]? = some s ∧ (d.own s).testBit (d.nn + b) = true := by
      intro b hb
      have := bit_lt b hb
      refine h 0 (d.nn + b) (by omega) ?_
      rw [hor, Nat.testBit_or, Nat.testBit_shiftLeft]
      simp [hb]
    cases S with
    | nil =>
      obtain ⟨b, hb⟩ := Nat.exists_testBit_of_ne_zero (code_ne_zero (X := X))
      obtain ⟨s, hs, _⟩ := bit b hb
      simp at hs
    | cons s S =>
      have hent : Entered d s X := by
        intro b hb
        obtain ⟨s', hs', hb'⟩ := bit b hb
        obtain rfl : s = s' := by simpa using hs'
        exact hb'
      obtain ⟨h0, hsym⟩ := hent.symbol c (hS s (by simp)) hX'
      obtain ⟨P, u, U, hP, hsyms, hne, hbit⟩ := ih (S := S) (fun Y hY => hX Y (by simp [hY]))
        (fun s' hs' => hS s' (by simp [hs'])) (by
          intro j b hb hf
          have := h (j + 1) b hb (by
            rw [hor, Nat.testBit_or, Nat.testBit_shiftLeft (i := d.width)]
            have e : d.width * (j + 1) + b = d.width + (d.width * j + b) := by
              rw [Nat.mul_succ]; omega
            rw [e, Nat.add_sub_cancel_left, hf]; simp)
          simpa using this)
      refine ⟨s :: P, u, U, by rw [hP]; rfl, by rw [List.map_cons, hsyms, hsym], ?_, hbit⟩
      intro s' hs'
      rcases List.mem_cons.mp hs' with rfl | hs'
      · exact h0
      · exact hne s' hs'

/-! ### Steps

In a good stack with the state `s` on top. -/

/-- The state allows a reduction by rule `r`. -/
def Allows (d : Data) (s r : Nat) : Prop :=
  2 ≤ r ∧ r ≤ d.nr ∧ subset (d.needs.get r) (d.own s) = true

omit c in
theorem Allows.of {F s r : Nat} (h : d.reduceOk F r = true) (hF : subset F (d.own s) = true) :
    Allows d s r := by
  obtain ⟨h1, h⟩ := sel_and.mp h
  obtain ⟨h2, h⟩ := sel_and.mp h
  exact ⟨ble_iff.mp h1, ble_iff.mp h2, subset_trans h hF⟩

omit c in
theorem subset_refl (a : Nat) : subset a a = true := subset_iff.mpr fun _ h => h

/-- `yydefact` of a state that is not the final one: an error, or a reduction. -/
theorem Good.default {s : Nat} {S : List Nat} (h : d.Good (s :: S)) :
    ∃ r : Nat, T.yydefact.get? s = some (r : Int) ∧ r < 65536 ∧ (s ≠ d.final → r = 0 ∨ Allows d s r) := by
  have hs := h.lt c s (by simp)
  refine ⟨digit 16 T.yydefact.packed s, ?_, digit_lt _ _ _, fun hf => ?_⟩
  · rw [c.yydefact.get hs]; simp
  · have := (state_ok c hs).2.2.1
    rw [defaultOk, sel_neg (by rwa [beq_iff])] at this
    by_cases h0 : digit 16 T.yydefact.packed s = 0
    · exact .inl h0
    · rw [sel_neg (by rwa [beq_iff])] at this
      exact .inr (Allows.of this (subset_refl _))

/-- `yypact` of a state. -/
theorem Good.pact {s : Nat} {S : List Nat} (h : d.Good (s :: S)) :
    ∃ b : Nat, T.yypact.get? s = some ((b : Int) - 2147483648) ∧ b < 2 ^ 32 ∧
      ((b : Int) - 2147483648 ≠ T.YYPACT_NINF → b ≤ 4294901760 ∧ d.rowKey b = b ∧
        subset (d.rowFacts b) (d.own s) = true) := by
  have hs := h.lt c s (by simp)
  refine ⟨digit 32 T.yypact.packed s, c.yypact.get hs, digit_lt _ _ _, fun hb => ?_⟩
  have := (state_ok c hs).2.1
  rw [rowOk, sel_neg (by rw [beq_iff]; intro e; rw [e, c.pactNinf] at hb; exact hb rfl)] at this
  obtain ⟨h1, this⟩ := sel_and.mp this
  obtain ⟨h2, h3⟩ := sel_and.mp this
  exact ⟨ble_iff.mp h3, beq_iff.mp h1, h2⟩

/-- `yypact[s] + X` is far from the end of an `int`. -/
theorem _root_.Cert.Checked.yypact_le {s v : Int} (h : T.yypact.get? s = some v) :
    v = T.YYPACT_NINF ∨ v ≤ 2147418112 := by
  have hs : 0 ≤ s ∧ s < T.yypact.size := by
    unfold Table.get? at h
    split at h
    · assumption
    · cases h
  obtain ⟨n, rfl⟩ := Int.eq_ofNat_of_zero_le hs.1
  have hn : n < d.ns := by have := c.yypact.size; omega
  have h' := c.yypact.get hn
  rw [h] at h'
  obtain rfl := Option.some.inj h'
  by_cases hb : ((digit 32 T.yypact.packed n : Int) - (2147483648 : Nat)) = T.YYPACT_NINF
  · exact .inl hb
  right
  have := (state_ok c hn).2.1
  rw [rowOk, sel_neg (by rw [beq_iff]; intro e; rw [e, c.pactNinf] at hb; exact hb rfl)] at this
  have := ble_iff.mp (sel_and.mp (sel_and.mp this).2).2
  omega

/-- The entry of `yytable` for a token of kind `X`, in a state with this `yypact`: there is none, or
it is an error, a reduction that the state allows, or a shift that gives a good stack. -/
theorem Good.token {s b X : Nat} {S : List Nat} (h : d.Good (s :: S)) (hb : d.rowKey b = b)
    (hF : subset (d.rowFacts b) (d.own s) = true) (hX : X < d.nt) :
    Yacc.entry T ((b : Int) - 2147483648 + X) X = some none ∨
    ∃ a : Int, Yacc.entry T ((b : Int) - 2147483648 + X) X = some (some a) ∧
      -32768 ≤ a ∧ a < 32768 ∧ (
      a = T.YYTABLE_NINF ∨ (∃ r : Nat, a = -r ∧ Allows d s r) ∨
      ∃ t : Nat, a = t ∧ 0 < t ∧ t < d.ns ∧ d.symbol t = X ∧ (3 ≤ X ∨ X = 0 ∧ t = d.final) ∧
        d.Good (t :: s :: S)) := by
  have hsy := c.symbols_le
  rcases entry_eq c ((b : Int) - 2147483648 + X) X with h0 | ⟨n, hn, hl, hc, he⟩
  · exact .inl h0
  right
  refine ⟨_, he, ?_⟩
  have hx := digit_lt 16 T.yytable.packed n
  refine ⟨by omega, by omega, ?_⟩
  have := (cells c hl).1
  rw [entryOk, force_eq, hc, show Nat.mod (Nat.add (X + 32768) 32768) 65536 = X by
      show (X + 32768 + 32768) % 65536 = X; omega,
    symbolCellOk, sel_pos (by rw [ble_iff]; exact hX), force_eq,
    show Nat.sub (Nat.add n 2147483648) X = b by show n + 2147483648 - X = b; omega,
    cellOk, sel_pos (by rwa [beq_iff]), actionOk] at this
  by_cases hle : digit 16 T.yytable.packed n ≤ 32768
  · rw [sel_pos (by rwa [ble_iff])] at this
    by_cases hN : digit 16 T.yytable.packed n = d.tableNinf
    · left; rw [c.tableNinf, hN]
    · rw [sel_neg (by rwa [beq_iff]), force_eq] at this
      exact .inr (.inl ⟨_, by show _ = -((32768 - _ : Nat) : Int); omega, Allows.of this hF⟩)
  · rw [sel_neg (by rwa [ble_iff]), force_eq] at this
    obtain ⟨h1, this⟩ := sel_and.mp this
    obtain ⟨h2, this⟩ := sel_and.mp this
    obtain ⟨h3, this⟩ := sel_and.mp this
    obtain ⟨h4, this⟩ := sel_and.mp this
    refine .inr (.inr ⟨digit 16 T.yytable.packed n - 32768, by omega, ble_iff.mp h2, ble_iff.mp h3,
      beq_iff.mp h4, ?_, .push ?_ (ble_iff.mp h3) (Holds.push (h.holds.mono (subset_trans h1 hF))) h⟩)
    · by_cases h5 : 3 ≤ X
      · exact .inl h5
      · rw [sel_neg (by rwa [ble_iff])] at this
        obtain ⟨h6, h7⟩ := sel_and.mp this
        exact .inr ⟨beq_iff.mp h6, beq_iff.mp h7⟩
    · have := ble_iff.mp h2
      show digit 16 T.yytable.packed n - 32768 ≠ 0
      exact Nat.pos_iff_ne_zero.mp this

/-! ### The potential -/

/-- What the states `P` add to the potential when they are above `u`. -/
noncomputable def extra (d : Data) (u : Nat) : List Nat → Nat
  | [] => 0
  | s :: P => d.share (P.headD u) (d.symbol s) + extra d u P

omit c in
theorem shares_append (P : List Nat) (u : Nat) (U : List Nat) :
    d.shares (P ++ u :: U) = extra d u P + d.shares (u :: U) := by
  induction P with
  | nil => simp [extra]
  | cons s P ih =>
    cases P with
    | nil => simp [extra, shares]
    | cons t P =>
      show d.share t (d.symbol s) + d.shares ((t :: P) ++ u :: U) = _
      rw [ih]
      show _ = d.share t (d.symbol s) + extra d u (t :: P) + _
      omega

omit c in
theorem heavy_cons (X : Nat) (rhs : List Nat) :
    d.heavy (X :: rhs) = if d.R ≤ d.weight X then d.weight X + d.heavy rhs else d.heavy rhs := by
  show sel (Nat.ble d.R (d.weight X)) (d.weight X + d.heavy rhs) (d.heavy rhs) = _
  by_cases h : d.R ≤ d.weight X
  · rw [sel_pos (by rwa [ble_iff]), ite_eq_left h]
  · rw [sel_neg (by rwa [ble_iff]), ite_eq_right h]

omit c in
theorem heavy_le (P : List Nat) (u : Nat) : d.heavy (P.map d.symbol) ≤ extra d u P := by
  induction P with
  | nil => exact Nat.zero_le _
  | cons s P ih =>
    rw [List.map_cons, heavy_cons, extra, share]
    split <;> omega

omit c in
/-- When every symbol derives the empty string, the first one is above `u`. -/
theorem first_le {w : Nat} (hR : 0 < d.R) (P : List Nat) (u : Nat) (hP : P ≠ [])
    (hh : d.heavy (P.map d.symbol) = 0) (hf : d.firstOk w (P.map d.symbol) = true) :
    (w + 1) * d.bnd u ≤ extra d u P := by
  induction P with
  | nil => exact absurd rfl hP
  | cons s P ih =>
    rw [List.map_cons, heavy_cons] at hh
    have hlight : ¬ d.R ≤ d.weight (d.symbol s) := by
      intro h; rw [ite_eq_left h] at hh; omega
    rw [ite_eq_right hlight] at hh
    rw [extra]
    cases P with
    | nil =>
      have hf : w + 1 ≤ d.weight (d.symbol s) := ble_iff.mp hf
      rw [share, ite_eq_right hlight, List.headD_nil]
      have := Nat.mul_le_mul_right (d.bnd u) hf
      omega
    | cons t P =>
      have := ih (by simp) hh hf
      omega

omit c in
theorem potential_lt {lhs u t : Nat} {P U : List Nat} (hs : (P ++ u :: U).headD 0 = (P.headD u))
    (hu : d.R * d.bnd u < d.M) (ht : d.R * d.bnd t < d.M) (hsym : d.symbol t = lhs)
    (hb : d.boundOk u lhs t = true) (hw : d.weightOk lhs (P.map d.symbol) = true) :
    d.potential (t :: u :: U) < d.potential (P ++ u :: U) := by
  have e1 : d.potential (t :: u :: U) =
      d.R * d.bnd t + (d.share u lhs + d.shares (u :: U)) := by
    rw [potential, shares, hsym]; rfl
  have e2 : d.potential (P ++ u :: U) =
      d.R * d.bnd (P.headD u) + (extra d u P + d.shares (u :: U)) := by
    rw [potential, hs, shares_append]
  rw [e1, e2]
  -- A left-hand side that derives the empty string.
  have light (hl : d.weight lhs + 1 ≤ d.R) :
      d.share u lhs = d.weight lhs * d.bnd u ∧ d.R * d.bnd t < d.bnd u ∧
      d.weight lhs * d.bnd u + d.bnd u ≤ d.R * d.bnd u := by
    rw [boundOk, sel_neg (by rw [ble_iff]; omega), ble_iff] at hb
    refine ⟨ite_eq_right (by omega), hb, ?_⟩
    rw [← Nat.succ_mul]; exact Nat.mul_le_mul_right _ hl
  have hheavy := heavy_le (d := d) P u
  by_cases h0 : d.heavy (P.map d.symbol) = 0
  · rw [weightOk, sel_pos (by rwa [beq_iff])] at hw
    obtain ⟨h1, h2⟩ := sel_and.mp hw
    obtain ⟨h3, h4, h5⟩ := light (ble_iff.mp h1)
    rw [h3]
    cases P with
    | nil => simp only [List.headD_nil, extra]; omega
    | cons s P =>
      have := first_le (by have := ble_iff.mp h1; omega) (s :: P) u (by simp) h0 h2
      rw [Nat.succ_mul] at this; omega
  · rw [weightOk, sel_neg (by rwa [beq_iff])] at hw
    by_cases hl : d.weight lhs + 1 ≤ d.R
    · rw [sel_pos (by rwa [ble_iff])] at hw
      have hw := ble_iff.mp hw
      obtain ⟨h3, h4, h5⟩ := light hl
      rw [h3]; omega
    · rw [sel_neg (by rwa [ble_iff])] at hw
      have hw : d.weight lhs + d.M ≤ d.heavy (P.map d.symbol) := ble_iff.mp hw
      rw [share, ite_eq_left (by omega)]; omega

/-! ### Reducing, and accepting -/

/-- The reduction by a rule that the state allows. The states `P` of the right-hand side, which is
`rhs` from right to left, are popped; `u` is below them. -/
theorem Good.reduce {s r : Nat} {S : List Nat} (h : d.Good (s :: S)) (hr : Allows d s r) :
    ∃ (lhs : Nat) (rhs P : List Nat) (u : Nat) (U : List Nat) (t : Nat),
      d.rules.get r = (lhs, rhs) ∧ d.nt < lhs ∧ T.yyr2.get? r = some (rhs.length : Int) ∧
      s :: S = P ++ u :: U ∧ P.map d.symbol = rhs ∧ Yacc.goto T r u = some (t : Int) ∧
      d.symbol t = lhs ∧ d.Good (t :: u :: U) ∧
      d.potential (t :: u :: U) < d.potential (s :: S) := by
  obtain ⟨h2, hrn, hsub⟩ := hr
  obtain ⟨lhs, rhs, he, hX, hr1, hr2, hl, hl', hneeds, hrest⟩ := rule_ok c (r := r) (by omega) hrn
  obtain ⟨hlt, hw⟩ := hrest (by omega)
  have hS := h.lt c
  have hA : lhs - d.nt < d.nn := by omega
  obtain ⟨P, u, U, hP, hsyms, _, hbit⟩ := Holds.pop c hA (S := s :: S)
    hX hS (hneeds ▸ h.holds.mono hsub)
  have hu : u < d.ns := hS u (by rw [hP]; simp)
  have hedge := goto_ok c hu hA (by omega) hbit
  rw [show d.nt + (lhs - d.nt) = lhs by omega] at hedge
  obtain ⟨h3, hedge⟩ := sel_and.mp hedge
  obtain ⟨h4, hedge⟩ := sel_and.mp hedge
  obtain ⟨h5, hedge⟩ := sel_and.mp hedge
  obtain ⟨h6, h7⟩ := sel_and.mp hedge
  have h3 := ble_iff.mp h3
  have h4 := ble_iff.mp h4
  have h5 := beq_iff.mp h5
  have hgood : d.Good (u :: U) := (hP ▸ h).drop
  refine ⟨lhs, rhs, P, u, U, _, he, hlt, hr2, hP, hsyms, goto_eq c hr1 hl hl' hu h3, h5,
    .push (by omega) h4 (Holds.push (hgood.holds.mono h6)) hgood, ?_⟩
  rw [hP]
  refine potential_lt ?_ (state_ok c hu).2.2.2.1 (state_ok c h4).2.2.2.1 h5 h7 (hsyms ▸ hw)
  cases P <;> rfl

/-- Accepting: above state 0, the stack has the right-hand side of rule 1, which is the start symbol
and the end of the input. -/
theorem Good.accept {S : List Nat} (h : d.Good (d.final :: S)) :
    ∃ P, d.final :: S = P ++ [0] ∧ P.map d.symbol = (d.rules.get 1).2 := by
  have hS := h.lt c
  have h1 := c.nr_pos
  obtain ⟨lhs, rhs, he, hX, _, _, _, _, hneeds, _⟩ := rule_ok c (r := 1) (by omega) h1
  have hlhs : lhs = d.nt := by have := c.accept; rwa [he] at this
  have hok := (state_ok c c.final_lt.2).2.2.1
  rw [defaultOk, sel_pos (by rw [beq_iff])] at hok
  rw [hneeds, hlhs, Nat.sub_self] at hok
  have := c.nn_pos
  obtain ⟨P, u, U, hP, hsyms, _, hbit⟩ := Holds.pop c (by omega) (S := d.final :: S)
    hX hS (h.holds.mono hok)
  obtain rfl := eq_zero_of_accept c (hS u (by rw [hP]; simp)) hbit
  have : d.Good (0 :: U) := (hP ▸ h).drop
  have hU : U = [] := by
    cases this with
    | base _ => rfl
    | push h0 _ _ _ => exact absurd rfl h0
  exact ⟨P, by rw [hP, hU], by rw [hsyms, he]⟩

/-- The stack at the start. -/
theorem Good.start : d.Good [0] := by
  refine .base fun j b hb hf => ?_
  have hs : 0 < d.ns := by have := c.final_lt; omega
  have hok := (state_ok c hs).1
  rw [symbolOk, sel_pos (by rw [beq_iff]), beq_iff] at hok
  have hz : (d.own 0) >>> d.nn = 0 := hok
  cases j with
  | zero => exact ⟨0, rfl, by simpa using hf⟩
  | succ j =>
    have hw : d.width = d.nn + 22 := rfl
    have : (d.own 0).testBit (d.nn + (22 + d.width * j + b)) = true := by
      rw [← hf]; congr 1; rw [Nat.mul_succ]; omega
    rw [← Nat.testBit_shiftRight, hz, Nat.zero_testBit] at this
    exact absurd this (by decide)

end
end Data
end Cert
