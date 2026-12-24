/-
`numbers::longest_number`: every loop ends where the pattern it stands for does,
and the best offer has the best score, `numScore`.
-/
import PgLexer.Proofs.NumbersValue
open Aeneas Aeneas.Std Result pg_lexer Flex

namespace ScanL.Numbers

set_option linter.auxLemma false

/-! ### The loops -/

theorem decinteger_end_loop_spec (s : Slice U8) (e : Usize) :
    numbers.decinteger_end_loop s e ⦃ r => r.val = sepEnd decdigit.has s.val e.val ⦄ := by
  unfold numbers.decinteger_end_loop
  reads [Classes.is_ascii_digit_eq]
  have he := sepEnd_eq (src := s.val) dec_zero e.val
  split
  · next h =>
    have hlt := lt_of_byteAt_ne (l := s.val) (i := e.val) (by
      intro e'; rw [e', dec_zero] at h; cases h)
    rw [ite_eq_left h] at he
    step as ⟨e1, h1⟩
    rw [he, ← h1]
    exact decinteger_end_loop_spec s e1
  · next h =>
    rw [ite_eq_right h] at he
    split
    · next h95 =>
      have h95 : byteAt s.val e.val = 95#u8 := h95
      have hlt := lt_of_byteAt_ne (l := s.val) (i := e.val) (by rw [h95]; decide)
      step as ⟨i1, h1⟩
      rw [h1]
      split
      · next h2 =>
        have hlt := lt_of_byteAt_ne (l := s.val) (i := e.val + 1) (by
          intro e'; rw [e', dec_zero] at h2; cases h2)
        rw [ite_eq_left ⟨h95, h2⟩] at he
        step as ⟨e1, h3⟩
        rw [he, ← h3]
        exact decinteger_end_loop_spec s e1
      · next h2 =>
        rw [ite_eq_right (by rintro ⟨-, h⟩; exact h2 h)] at he
        rw [WP.spec_ok, he]
    · next h95 =>
      rw [ite_eq_right (by rintro ⟨h, -⟩; exact h95 h)] at he
      rw [WP.spec_ok, he]
termination_by s.val.length - e.val
decreasing_by all_goals scalar_decr_tac

theorem decinteger_end_spec (s : Slice U8) (start : Usize) (h : start.val < s.val.length) :
    numbers.decinteger_end s start ⦃ r => r.val = sepEnd decdigit.has s.val (start.val + 1) ⦄ := by
  unfold numbers.decinteger_end
  step as ⟨e, he⟩
  rw [← he]; exact decinteger_end_loop_spec s e

theorem digit_value_radix (b : U8) {r : Radix} {base : U32} (hb : base.val = r.base) :
    ∃ o, numbers.digit_value b base = ok o ∧ o.isSome = r.digit b := by
  obtain ⟨o, h, ho⟩ := ok_of_spec (digit_value_spec b base)
  refine ⟨o, h, ?_⟩
  rw [← isDigit_radix r, ← hb]
  cases o with
  | none => exact (show isDigit base.val b = false from ho).symm
  | some d => exact ho.1.symm

theorem radix_digits_end_loop_spec (s : Slice U8) {r : Radix} {base : U32} (hb : base.val = r.base)
    (e : Usize) :
    numbers.radix_digits_end_loop s base e ⦃ x => x.val = sepEnd r.digit s.val e.val ⦄ := by
  unfold numbers.radix_digits_end_loop
  obtain ⟨o, h, ho⟩ := digit_value_radix (byteAt s.val e.val) hb
  reads [h, core.option.Option.is_some, ho]
  have he := sepEnd_eq (src := s.val) r.digit_zero e.val
  split
  · next h =>
    have hlt := lt_of_byteAt_ne (l := s.val) (i := e.val) (by
      intro e'; rw [e', r.digit_zero] at h; cases h)
    rw [ite_eq_left h] at he
    step as ⟨e1, h1⟩
    rw [he, ← h1]
    exact radix_digits_end_loop_spec s hb e1
  · next h =>
    rw [ite_eq_right h] at he
    split
    · next h95 =>
      have h95 : byteAt s.val e.val = 95#u8 := h95
      have hlt := lt_of_byteAt_ne (l := s.val) (i := e.val) (by rw [h95]; decide)
      step as ⟨i1, h1⟩
      obtain ⟨o1, h2, ho1⟩ := digit_value_radix (byteAt s.val i1.val) hb
      reads [h2, core.option.Option.is_some, ho1]
      rw [h1]
      split
      · next h2 =>
        have hlt := lt_of_byteAt_ne (l := s.val) (i := e.val + 1) (by
          intro e'; rw [e', r.digit_zero] at h2; cases h2)
        rw [ite_eq_left ⟨h95, h2⟩] at he
        step as ⟨e1, h3⟩
        rw [he, ← h3]
        exact radix_digits_end_loop_spec s hb e1
      · next h2 =>
        rw [ite_eq_right (by rintro ⟨-, h⟩; exact h2 h)] at he
        rw [WP.spec_ok, he]
    · next h95 =>
      rw [ite_eq_right (by rintro ⟨h, -⟩; exact h95 h)] at he
      rw [WP.spec_ok, he]
termination_by s.val.length - e.val
decreasing_by all_goals scalar_decr_tac

theorem has_separator_loop_spec (s : Slice U8) (e i : Usize) :
    numbers.has_separator_loop s e i ⦃ b => b = hasSep s.val i.val e.val ⦄ := by
  unfold numbers.has_separator_loop
  rw [hasSep_eq]
  split
  · next h =>
    have h : i.val < e.val := h
    reads []
    split
    · next h95 =>
      have h95 : byteAt s.val i.val = 95#u8 := h95
      rw [WP.spec_ok]; simp [h, h95]
    · next h95 =>
      have h95 : ¬ byteAt s.val i.val = 95#u8 := h95
      step as ⟨i2, h2⟩
      apply WP.spec_mono (has_separator_loop_spec s e i2)
      intro b hb
      rw [hb, h2]; simp [h, h95]
  · next h =>
    have h : ¬ i.val < e.val := h
    rw [WP.spec_ok]; simp [h]
termination_by e.val - i.val
decreasing_by scalar_decr_tac

theorem ident_cont_end_loop_spec (s : Slice U8) (p : Usize) :
    idents.ident_cont_end_loop s p ⦃ r => r.val = identEnd s.val p.val ⦄ := by
  unfold idents.ident_cont_end_loop
  reads [Classes.is_ident_cont_eq]
  split
  · next h =>
    have hlt := lt_of_byteAt_ne (l := s.val) (i := p.val) (by
      intro e'; rw [e', cont_zero] at h; cases h)
    step as ⟨p1, h1⟩
    rw [identEnd_cont h, ← h1]
    exact ident_cont_end_loop_spec s p1
  · next h =>
    rw [WP.spec_ok, identEnd_stop (by simpa using h)]
termination_by s.val.length - p.val
decreasing_by scalar_decr_tac

/-- `numbers::junk_end`, with the score of what it finds. -/
theorem junk_end_spec (s : Slice U8) (a b : Usize) :
    numbers.junk_end s a b
      ⦃ o => ∀ k, junkScore s.val a.val b.val k = o.elim 0 fun e => score k e.val ⦄ := by
  unfold numbers.junk_end junkScore
  reads [Classes.is_ident_start_eq]
  split
  · next h =>
    step with ident_cont_end_loop_spec as ⟨e, he⟩
    intro k; simp [h, he]
  · next h =>
    step with has_separator_loop_spec as ⟨b1, hb⟩
    split
    · next h1 =>
      step with ident_cont_end_loop_spec as ⟨e, he⟩
      intro k; simp [← hb, h1, he]
    · next h1 =>
      rw [WP.spec_ok]; intro k; simp [← hb, h1, h]

/-! ### Offers -/

/-- The rule's number in INITIAL. -/
def ruleNo : numbers.Rule → Nat
  | .Decinteger => 25
  | .Hexinteger => 26
  | .Octinteger => 27
  | .Bininteger => 28
  | .Hexfail => 29
  | .Octfail => 30
  | .Binfail => 31
  | .Numeric => 32
  | .Numericfail => 33
  | .Real => 34
  | .Realfail => 35
  | .IntegerJunk => 36
  | .NumericJunk => 37
  | .RealJunk => 38

theorem ruleNo_bounds (a : numbers.Rule) : 25 ≤ ruleNo a ∧ ruleNo a ≤ 38 := by
  cases a <;> decide

theorem rule_disc (a : numbers.Rule) : (a.read_discriminant).val = (ruleNo a : Int) - 25 := by
  cases a <;> simp [numbers.Rule.read_discriminant, ruleNo]

theorem rule_lt (a b : numbers.Rule) :
    core.cmp.PartialOrd.lt.trait_default numbers.Rule.Insts.CoreCmpPartialOrdRule a b =
      ok (decide (ruleNo a < ruleNo b)) := by
  have h : (compare (a.read_discriminant).val (b.read_discriminant).val = .lt) ↔
      ruleNo a < ruleNo b := by
    rw [compare_lt_iff_lt, rule_disc, rule_disc]; omega
  unfold core.cmp.PartialOrd.lt.trait_default core.cmp.PartialOrd.lt.default
    core.cmp.PartialOrd.lt_body
  simp only [numbers.Rule.Insts.CoreCmpPartialOrdRule.partial_cmp,
    numbers.Rule.Insts.CoreCmpOrd.cmp, bind_ok, bind_tc_ok]
  congr 1
  rw [decide_eq_decide, ← h]
  exact Option.some_inj

/-- What a match scores. -/
def scoreOf (b : numbers.Longest) : Nat := score (ruleNo b.rule) b.end.val

theorem offer_spec (b : numbers.Longest) (e : Usize) (r : numbers.Rule) :
    b.offer e r ⦃ b' => scoreOf b' = max (scoreOf b) (score (ruleNo r) e.val) ⦄ := by
  have h1 := ruleNo_bounds r
  have h2 := ruleNo_bounds b.rule
  unfold numbers.Longest.offer
  rw [rule_lt]
  simp only [bind_ok, scoreOf, score]
  split
  · next h => rw [WP.spec_ok]; simp only; scalar_tac
  · next h =>
    split
    · next he =>
      subst he
      split
      · next h => rw [WP.spec_ok]; simp only [decide_eq_true_eq] at h ⊢; omega
      · next h => rw [WP.spec_ok]; simp only [decide_eq_true_eq] at h ⊢; omega
    · next he => rw [WP.spec_ok]; scalar_tac

/-- One arm of `numbers::offer_radix_integer`. -/
theorem radix_arm_spec (s : Slice U8) (start : Usize) (best : numbers.Longest) {r : Radix}
    {base : U32} {k1 k2 : numbers.Rule} (hb : base.val = r.base) (h1 : ruleNo k1 = r.rule)
    (h2 : ruleNo k2 = r.fail) (hlt : start.val + 1 < s.val.length) :
    (do
      let i2 ← start + 2#usize
      let e ← numbers.radix_digits_end s i2 base
      let best1 ← if e > i2 then best.offer e k1 else ok best
      let fail_end ← if byteAt s.val i2.val = 95#u8 then start + 3#usize else ok i2
      best1.offer fail_end k2)
      ⦃ b => scoreOf b = max (scoreOf best) (max
        (if start.val + 2 < sepEnd r.digit s.val (start.val + 2) then
          score r.rule (sepEnd r.digit s.val (start.val + 2)) else 0)
        (score r.fail (if byteAt s.val (start.val + 2) = 95#u8 then start.val + 3
          else start.val + 2))) ⦄ := by
  step as ⟨i2, hi2⟩
  step with radix_digits_end_loop_spec s hb i2 as ⟨e, he⟩
  rw [hi2] at he
  apply WP.spec_bind (Pₘ := fun b => scoreOf b = max (scoreOf best)
    (if start.val + 2 < sepEnd r.digit s.val (start.val + 2) then
      score r.rule (sepEnd r.digit s.val (start.val + 2)) else 0))
  · split
    · next h =>
      have h : i2.val < e.val := h
      rw [ite_eq_left (by omega), ← he, ← h1]; exact offer_spec _ _ _
    · next h =>
      have h : ¬ i2.val < e.val := h
      rw [ite_eq_right (by omega), WP.spec_ok]; omega
  · intro b hb
    apply WP.spec_bind (Pₘ := fun x => x.val =
      if byteAt s.val (start.val + 2) = 95#u8 then start.val + 3 else start.val + 2)
    · rw [hi2]
      split
      · next h =>
        have := lt_of_byteAt_ne (l := s.val) (i := start.val + 2) (by rw [h]; decide)
        step as ⟨x, hx⟩
        exact hx
      · next h => rw [WP.spec_ok]; exact hi2
    · intro x hx
      apply WP.spec_mono (offer_spec b x k2)
      intro b' hb'
      rw [hb', hb, h2, hx, Nat.max_assoc]

theorem offer_radix_spec (s : Slice U8) (start : Usize) (best : numbers.Longest)
    (hlt : start.val < s.val.length) :
    numbers.offer_radix_integer s start best
      ⦃ b => scoreOf b = max (scoreOf best) (radixScore s.val start.val) ⦄ := by
  unfold numbers.offer_radix_integer radixScore
  step as ⟨i, hi⟩
  reads []
  rw [hi]
  have go : ∀ {r : Radix} {base : U32} {k1 k2 : numbers.Rule},
      radixOf (byteAt s.val (start.val + 1)) = some r → base.val = r.base → ruleNo k1 = r.rule →
      ruleNo k2 = r.fail →
      (do
        let i2 ← start + 2#usize
        let e ← numbers.radix_digits_end s i2 base
        let best1 ← if e > i2 then best.offer e k1 else ok best
        let fail_end ← if byteAt s.val i2.val = 95#u8 then start + 3#usize else ok i2
        best1.offer fail_end k2)
        ⦃ b => scoreOf b = max (scoreOf best) (match radixOf (byteAt s.val (start.val + 1)) with
          | none => 0
          | some r => max
            (if start.val + 2 < sepEnd r.digit s.val (start.val + 2) then
              score r.rule (sepEnd r.digit s.val (start.val + 2)) else 0)
            (score r.fail (if byteAt s.val (start.val + 2) = 95#u8 then start.val + 3
              else start.val + 2))) ⦄ := by
    intro r base k1 k2 hr hb h1 h2
    have : start.val + 1 < s.val.length := lt_of_byteAt_ne (by
      intro e; rw [e, show radixOf 0#u8 = none from rfl] at hr; cases hr)
    rw [hr]
    exact radix_arm_spec s start best hb h1 h2 this
  split
  · next h => exact go (r := .hex) (by rw [h]; rfl) rfl rfl rfl
  · next h => exact go (r := .hex) (by rw [h]; rfl) rfl rfl rfl
  · next h => exact go (r := .oct) (by rw [h]; rfl) rfl rfl rfl
  · next h => exact go (r := .oct) (by rw [h]; rfl) rfl rfl rfl
  · next h => exact go (r := .bin) (by rw [h]; rfl) rfl rfl rfl
  · next h => exact go (r := .bin) (by rw [h]; rfl) rfl rfl rfl
  · next h1 h2 h3 h4 h5 h6 =>
    have h1 : ¬ byteAt s.val (start.val + 1) = 120#u8 := h1
    have h2 : ¬ byteAt s.val (start.val + 1) = 88#u8 := h2
    have h3 : ¬ byteAt s.val (start.val + 1) = 111#u8 := h3
    have h4 : ¬ byteAt s.val (start.val + 1) = 79#u8 := h4
    have h5 : ¬ byteAt s.val (start.val + 1) = 98#u8 := h5
    have h6 : ¬ byteAt s.val (start.val + 1) = 66#u8 := h6
    rw [WP.spec_ok]
    simp only [radixOf, h1, h2, h3, h4, h5, h6, or_self, ite_false, Nat.max_zero]

/-- Offer what `numbers::junk_end` found, if anything. -/
theorem offer_opt_spec (best : numbers.Longest) (r : numbers.Rule) (o : Option Usize) :
    (match o with
      | none => ok best
      | some e => best.offer e r)
      ⦃ b => scoreOf b = max (scoreOf best) (o.elim 0 fun e => score (ruleNo r) e.val) ⦄ := by
  cases o with
  | none => simp only; rw [WP.spec_ok]; simp
  | some e => exact offer_spec best e r

/-- Offer a match under a condition. -/
theorem offer_if_spec {c : Prop} [Decidable c] {best : numbers.Longest} {m : Result numbers.Longest}
    {n : Nat} (h : c → m ⦃ b => scoreOf b = max (scoreOf best) n ⦄) :
    (if c then m else ok best) ⦃ b => scoreOf b = max (scoreOf best) (if c then n else 0) ⦄ := by
  split
  · next hc => exact h hc
  · next hc => rw [WP.spec_ok, Nat.max_zero]

byte_match e_match : numbers.longest_number.match_2 2 = fun b => b == 101#u8 || b == 69#u8
byte_match sign_match : operators.operator_cut_loop.match_1 2 = fun b => b == 43#u8 || b == 45#u8

/-- `numbers::longest_number` has the best score. -/
theorem longest_number_score (s : Slice U8) (start : Usize)
    (h : decdigit.has (byteAt s.val start.val) = true ∨ byteAt s.val start.val = 46#u8 ∧
      decdigit.has (byteAt s.val (start.val + 1)) = true) :
    numbers.longest_number s start ⦃ b =>
      scoreOf b = max (score 38 start.val) (numScore s.val start.val) ⦄ := by
  unfold numbers.longest_number
  reads [Classes.is_ascii_digit_eq]
  apply WP.spec_bind (Pₘ := fun p => p.2.val ≤ s.val.length ∧
    max (scoreOf p.1) (expScore s.val p.2.val) = max (score 38 start.val) (numScore s.val start.val))
  · split
    · next h1 =>
      have hlt := lt_of_byteAt_ne (l := s.val) (i := start.val) (by
        intro e; rw [e, dec_zero] at h1; cases h1)
      step with decinteger_end_spec s start hlt as ⟨d, hd⟩
      have hdl : d.val ≤ s.val.length := by rw [hd]; exact sepEnd_le dec_zero (by omega)
      step with offer_spec as ⟨best1, hb1⟩
      step with offer_if_spec (c := byteAt s.val start.val = 48#u8)
        (fun _ => offer_radix_spec s start best1 hlt) as ⟨best2, hb2⟩
      step with junk_end_spec as ⟨o, ho⟩
      step with offer_opt_spec as ⟨best3, hb3⟩
      rw [← ho] at hb3
      have hn : numScore s.val start.val = max (score 25 d.val)
          (max (if byteAt s.val start.val = 48#u8 then radixScore s.val start.val else 0)
            (max (junkScore s.val start.val d.val 36)
              (if byteAt s.val d.val = 46#u8 then dotScore s.val d.val
                else expScore s.val d.val))) := by
        rw [numScore, ite_eq_left h1, ← hd]
      split
      · next hdot =>
        have hdot : byteAt s.val d.val = 46#u8 := hdot
        have hdlt := lt_of_byteAt_ne (l := s.val) (i := d.val) (by rw [hdot]; decide)
        step as ⟨i1, hi1⟩
        apply WP.spec_bind (Pₘ := fun f : Usize => f.val =
          if decdigit.has (byteAt s.val (d.val + 1)) then sepEnd decdigit.has s.val (d.val + 2)
          else d.val + 1)
        · rw [hi1]
          split
          · next hdig =>
            have := lt_of_byteAt_ne (l := s.val) (i := d.val + 1) (by
              intro e; rw [e, dec_zero] at hdig; cases hdig)
            apply WP.spec_mono (decinteger_end_spec s i1 (by omega))
            intro r hr; rw [hr, hi1]
          · next hdig => rw [WP.spec_ok, hi1]
        · intro f hf
          have hfl : f.val ≤ s.val.length := by
            rw [hf]
            split
            · next hdig =>
              have := lt_of_byteAt_ne (l := s.val) (i := d.val + 1) (by
                intro e; rw [e, dec_zero] at hdig; cases hdig)
              exact sepEnd_le dec_zero (by omega)
            · omega
          step with offer_spec as ⟨best4, hb4⟩
          apply WP.spec_bind (Pₘ := fun b => scoreOf b = max (scoreOf best4)
            (if byteAt s.val (d.val + 1) = 46#u8 then score 33 (d.val + 2) else 0))
          · rw [hi1]
            apply offer_if_spec
            intro h46
            have := lt_of_byteAt_ne (l := s.val) (i := d.val + 1) (by rw [h46]; decide)
            step as ⟨i4, hi4⟩
            rw [← hi4]; exact offer_spec _ _ _
          · intro best5 hb5
            step with junk_end_spec as ⟨o1, ho1⟩
            step with offer_opt_spec as ⟨l, hl⟩
            rw [← ho1, hi1] at hl
            refine ⟨hfl, ?_⟩
            rw [hn, ite_eq_left hdot, dotScore, ← hf, hl, hb5, hb4, hb3, hb2, hb1]
            simp only [Nat.max_assoc, scoreOf, ruleNo]
      · next hdot =>
        rw [WP.spec_ok]
        refine ⟨hdl, ?_⟩
        rw [hn, ite_eq_right hdot, hb3, hb2, hb1]
        simp only [Nat.max_assoc, scoreOf, ruleNo]
    · next h1 =>
      obtain ⟨h46, hdig⟩ := h.resolve_left h1
      have hlt := lt_of_byteAt_ne (l := s.val) (i := start.val + 1) (by
        intro e; rw [e, dec_zero] at hdig; cases hdig)
      step as ⟨i, hi⟩
      step with decinteger_end_spec s i (by omega) as ⟨f, hf⟩
      have hfl : f.val ≤ s.val.length := by rw [hf]; exact sepEnd_le dec_zero (by omega)
      step with offer_spec as ⟨best1, hb1⟩
      step with junk_end_spec as ⟨o, ho⟩
      step with offer_opt_spec as ⟨l, hl⟩
      rw [← ho, hi] at hl
      rw [hi] at hf
      refine ⟨hfl, ?_⟩
      rw [numScore, ite_eq_right h1, ← hf, hl, hb1]
      simp only [Nat.max_assoc, scoreOf, ruleNo]
  · rintro ⟨best, x⟩ ⟨hx, hb⟩
    have e1 : ∀ c : U8, ((c == 101#u8 || c == 69#u8) = true) ↔ (c = 101#u8 ∨ c = 69#u8) := by simp
    have e2 : ∀ c : U8, ((c == 43#u8 || c == 45#u8) = true) ↔ (c = 43#u8 ∨ c = 45#u8) := by simp
    simp only [uncurry_apply_pair, e_match, sign_match, bind_ok, e1, e2] at hx hb ⊢
    rw [← hb, expScore]
    split
    · next he =>
      have hxlt : x.val < s.val.length := lt_of_byteAt_ne (by
        rcases he with h | h <;> rw [h] <;> decide)
      step as ⟨i1, hi1⟩
      simp only [hi1]
      apply WP.spec_bind (Pₘ := fun y : Usize => y.val =
        if byteAt s.val (x.val + 1) = 43#u8 ∨ byteAt s.val (x.val + 1) = 45#u8 then x.val + 2
        else x.val + 1)
      · split
        · next hs =>
          have := lt_of_byteAt_ne (l := s.val) (i := x.val + 1) (by
            rcases hs with h | h <;> rw [h] <;> decide)
          step as ⟨y, hy⟩
          exact hy
        · next hs => rw [WP.spec_ok, hi1]
      · intro y hy
        rw [← hy]
        apply WP.spec_bind (Pₘ := fun b => scoreOf b = max (scoreOf best)
          (if decdigit.has (byteAt s.val y.val) = true then
            max (score 34 (sepEnd decdigit.has s.val (y.val + 1)))
              (junkScore s.val y.val (sepEnd decdigit.has s.val (y.val + 1)) 38)
          else 0))
        · apply offer_if_spec
          intro hdig
          step with decinteger_end_spec s y (lt_of_byteAt_ne (by
            intro e; rw [e, dec_zero] at hdig; cases hdig)) as ⟨g, hg⟩
          step with offer_spec as ⟨best2, hb2⟩
          step with junk_end_spec as ⟨o, ho⟩
          apply WP.spec_mono (offer_opt_spec _ _ _)
          intro b hb
          rw [hb, ← ho, hb2, ← hg, Nat.max_assoc]; rfl
        · intro best1 hb1
          rw [← Nat.max_assoc, ← hb1]
          apply offer_if_spec
          intro hs
          have := lt_of_byteAt_ne (l := s.val) (i := x.val + 1) (by
            rcases hs with h | h <;> rw [h] <;> decide)
          step as ⟨i4, hi4⟩
          rw [← hi4]; exact offer_spec _ _ _
    · next he => rw [WP.spec_ok, Nat.max_zero]

/-! ### The best match is flex's -/

/-- `P` holds of the match that scores `n`. -/
def Comes (P : Nat → Nat → Prop) (n : Nat) : Prop := ∀ k e, k ≤ 38 → score k e = n → P k e

theorem Comes.zero {P : Nat → Nat → Prop} : Comes P 0 := by
  intro k e hk h; unfold score at h; omega

theorem Comes.max {P : Nat → Nat → Prop} {a b : Nat} (ha : Comes P a) (hb : Comes P b) :
    Comes P (max a b) := by
  intro k e hk h
  rcases Nat.le_total a b with hab | hab
  · rw [Nat.max_eq_right hab] at h; exact hb k e hk h
  · rw [Nat.max_eq_left hab] at h; exact ha k e hk h

theorem Comes.ite {P : Nat → Nat → Prop} {c : Prop} [Decidable c] {a b : Nat}
    (ha : c → Comes P a) (hb : ¬ c → Comes P b) : Comes P (if c then a else b) := by
  split
  · next h => exact ha h
  · next h => exact hb h

theorem Comes.score {P : Nat → Nat → Prop} {k e : Nat} (hk : k ≤ 38) (h : P k e) :
    Comes P (score k e) := by
  intro k' e' hk' he
  obtain ⟨rfl, rfl⟩ := score_inj (by omega) (by omega) he
  exact h

/-- What the action of the rule `k` needs to know of a match from `i` to `e`. -/
structure Shape (src : List U8) (i k e : Nat) : Prop where
  dec : k = 25 → decdigit.has (byteAt src i) = true ∧ e = sepEnd decdigit.has src (i + 1)
  dots : k = 33 → decdigit.has (byteAt src i) = true ∧ e = sepEnd decdigit.has src (i + 1) + 2
  radix : ∀ r : Radix, k = r.rule → byteAt src i = 48#u8 ∧ radixOf (byteAt src (i + 1)) = some r ∧
    i + 2 < e ∧ e = sepEnd r.digit src (i + 2)

theorem Radix.rule_bounds (r : Radix) : 26 ≤ r.rule ∧ r.rule ≤ 28 ∧ r.fail = r.rule + 3 := by
  cases r <;> decide

theorem Radix.rule_inj {r r' : Radix} (h : r.rule = r'.rule) : r = r' := by
  cases r <;> cases r' <;> first | rfl | exact absurd h (by decide)

/-- A match by any other rule. -/
theorem Shape.other {src : List U8} {i k e : Nat} (h : k ≠ 25 ∧ k ≠ 33 ∧ ¬ (26 ≤ k ∧ k ≤ 28)) :
    Shape src i k e :=
  ⟨fun h' => absurd h' h.1, fun h' => absurd h' h.2.1, fun r h' => absurd (by
    have := r.rule_bounds; omega) h.2.2⟩

theorem comes_junk {src : List U8} {i a b k : Nat} (h : 36 ≤ k ∧ k ≤ 38) :
    Comes (Shape src i) (junkScore src a b k) :=
  .ite (fun _ => .score h.2 (.other (by omega))) (fun _ => .zero)

theorem comes_exp {src : List U8} {i x : Nat} : Comes (Shape src i) (expScore src x) :=
  .ite (fun _ => .max
    (.ite (fun _ => .max (.score (by omega) (.other (by omega))) (comes_junk (by omega)))
      (fun _ => .zero))
    (.ite (fun _ => .score (by omega) (.other (by omega))) (fun _ => .zero))) (fun _ => .zero)

theorem numScore_shape (src : List U8) (i : Nat) : Comes (Shape src i) (numScore src i) := by
  unfold numScore
  refine .ite (fun hd => .max (.score (by omega) ?_) (.max (.ite (fun hz => ?_) (fun _ => .zero))
    (.max (comes_junk (by omega)) (.ite (fun _ => ?_) (fun _ => comes_exp)))))
    (fun _ => .max (.score (by omega) (.other (by omega)))
      (.max (comes_junk (by omega)) comes_exp))
  · exact ⟨fun _ => ⟨hd, rfl⟩, fun h => absurd h (by decide), fun r h => absurd h (by
      have := r.rule_bounds; omega)⟩
  · unfold radixScore
    split
    · exact .zero
    · next r hr =>
      have hb := r.rule_bounds
      refine .max (.ite (fun hlt => .score (by omega) ?_) (fun _ => .zero))
        (.score (by omega) (.other (by omega)))
      refine ⟨fun h => absurd h (by omega), fun h => absurd h (by omega), fun r' h => ?_⟩
      cases Radix.rule_inj h
      exact ⟨hz, hr, hlt, rfl⟩
  · exact .max (.score (by omega) (.other (by omega))) (.max
      (.ite (fun _ => .score (by omega) ⟨fun h => absurd h (by decide), fun _ => ⟨hd, rfl⟩,
        fun r h => absurd h (by have := r.rule_bounds; omega)⟩) (fun _ => .zero))
      (.max (comes_junk (by omega)) comes_exp))

/-- `numbers::longest_number` finds the match that flex takes. -/
theorem longest_number_spec (s : Slice U8) (start : Usize)
    (h : decdigit.has (byteAt s.val start.val) = true ∨ byteAt s.val start.val = 46#u8 ∧
      decdigit.has (byteAt s.val (start.val + 1)) = true) :
    numbers.longest_number s start ⦃ b =>
      choice .initial s.val start.val = some (ruleNo b.rule, b.end.val - start.val) ∧
      start.val < b.end.val ∧ b.end.val ≤ s.val.length ∧
      Shape s.val start.val (ruleNo b.rule) b.end.val ⦄ := by
  obtain ⟨k, e, h1, h2, h3, h4, h5⟩ := choice_number h
  apply WP.spec_mono (longest_number_score s start h)
  intro b hb
  have hk := ruleNo_bounds b.rule
  rw [Nat.max_eq_right (by rw [← h5]; unfold score; omega), ← h5] at hb
  obtain ⟨rfl, rfl⟩ := score_inj (by omega) (by omega) hb
  have := choice_le h1
  exact ⟨h1, h2, by omega, numScore_shape _ _ _ _ h4 h5⟩

end ScanL.Numbers
