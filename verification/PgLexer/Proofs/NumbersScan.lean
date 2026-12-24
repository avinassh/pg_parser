/-
Numbers, what flex chooses: the best of the matches that `numbers.rs` works
out one by one (`numScore`).
-/
import PgLexer.Proofs.NumbersChoice
open Aeneas Aeneas.Std Result pg_lexer Flex

namespace ScanL.Numbers

variable {src : List U8}

/-! ### Runs of digits -/

/-- Where the longest `(_?{digit})*` from `i` ends, for the digits `p`. -/
def sepEnd (p : U8 → Bool) (src : List U8) (i : Nat) : Nat :=
  if i < src.length then
    if p (byteAt src i) then sepEnd p src (i + 1)
    else if byteAt src i = 95#u8 ∧ p (byteAt src (i + 1)) then sepEnd p src (i + 2)
    else i
  else i
termination_by src.length - i

theorem sepEnd_eq {p : U8 → Bool} (h0 : p 0#u8 = false) (i : Nat) :
    sepEnd p src i =
      if p (byteAt src i) then sepEnd p src (i + 1)
      else if byteAt src i = 95#u8 ∧ p (byteAt src (i + 1)) then sepEnd p src (i + 2)
      else i := by
  rw [sepEnd]
  by_cases hi : i < src.length
  · rw [ite_eq_left hi]
  · rw [ite_eq_right hi, byteAt_of_le (by omega), h0]; simp

/-- Along a run of digits: from its end back to where it starts. -/
theorem sepEnd_induct {p : U8 → Bool} (h0 : p 0#u8 = false) {C : Nat → Prop}
    (digit : ∀ i, i < src.length → p (byteAt src i) = true →
      sepEnd p src i = sepEnd p src (i + 1) → C (i + 1) → C i)
    (under : ∀ i, i + 1 < src.length → p (byteAt src i) = false → byteAt src i = 95#u8 →
      p (byteAt src (i + 1)) = true → sepEnd p src i = sepEnd p src (i + 2) → C (i + 2) → C i)
    (stop : ∀ i, p (byteAt src i) = false →
      ¬ (byteAt src i = 95#u8 ∧ p (byteAt src (i + 1)) = true) → sepEnd p src i = i → C i)
    (i : Nat) : C i := by
  have hlt : ∀ j, p (byteAt src j) = true → j < src.length := fun j h =>
    lt_of_byteAt_ne (by rintro e; rw [e, h0] at h; cases h)
  induction hn : src.length - i using Nat.strongRecOn generalizing i with
  | _ n ih =>
    have he := sepEnd_eq (src := src) h0 i
    by_cases h : p (byteAt src i) = true
    · have := hlt i h
      exact digit i this h (by rw [he, ite_eq_left h]) (ih _ (by omega) (i + 1) rfl)
    · rw [ite_eq_right h] at he
      by_cases h' : byteAt src i = 95#u8 ∧ p (byteAt src (i + 1)) = true
      · have := hlt (i + 1) h'.2
        exact under i this (by simpa using h) h'.1 h'.2 (by rw [he, ite_eq_left h'])
          (ih _ (by omega) (i + 2) rfl)
      · exact stop i (by simpa using h) h' (by rw [he, ite_eq_right h'])

theorem sepEnd_le {p : U8 → Bool} (h0 : p 0#u8 = false) {i : Nat} (h : i ≤ src.length) :
    sepEnd p src i ≤ src.length := by
  induction i using sepEnd_induct (src := src) h0 with
  | digit i hi _ he ih => rw [he]; exact ih hi
  | under i hi _ _ _ he ih => rw [he]; exact ih hi
  | stop i _ _ he => rw [he]; exact h

theorem le_sepEnd (p : U8 → Bool) (src : List U8) (i : Nat) : i ≤ sepEnd p src i := by
  fun_induction sepEnd <;> omega

/-- No digit follows, nor `_` and a digit. -/
theorem sepEnd_stop {p : U8 → Bool} (h0 : p 0#u8 = false) (i : Nat) :
    p (byteAt src (sepEnd p src i)) = false ∧
      ¬ (byteAt src (sepEnd p src i) = 95#u8 ∧ p (byteAt src (sepEnd p src i + 1)) = true) := by
  induction i using sepEnd_induct (src := src) h0 with
  | digit i _ _ he ih => rw [he]; exact ih
  | under i _ _ _ _ he ih => rw [he]; exact ih
  | stop i h1 h2 he => rw [he]; exact ⟨h1, h2⟩

/-- Where a run of {ident_cont} ends. -/
def identEnd (src : List U8) (i : Nat) : Nat := i + span ident_cont.has (src.drop i)

theorem cont_zero : ident_cont.has 0#u8 = false := by decide

theorem identEnd_eq (i : Nat) :
    identEnd src i = if ident_cont.has (byteAt src i) then identEnd src (i + 1) else i := by
  unfold identEnd
  by_cases hi : i < src.length
  · rw [span_drop hi]; split <;> omega
  · rw [List.drop_eq_nil_of_le (by omega), byteAt_of_le (by omega), cont_zero]; simp

theorem le_identEnd (src : List U8) (i : Nat) : i ≤ identEnd src i := by unfold identEnd; omega

theorem identEnd_le {i : Nat} (h : i ≤ src.length) : identEnd src i ≤ src.length :=
  add_span_le _ h

theorem identEnd_cont {i : Nat} (h : ident_cont.has (byteAt src i) = true) :
    identEnd src i = identEnd src (i + 1) := by rw [identEnd_eq, ite_eq_left h]

theorem identEnd_stop {i : Nat} (h : ident_cont.has (byteAt src i) = false) :
    identEnd src i = i := by rw [identEnd_eq, ite_eq_right (by simp [h])]

/-- Digits and the `_` among them are {ident_cont}. -/
theorem identEnd_sepEnd {p : U8 → Bool} (h0 : p 0#u8 = false)
    (hp : ∀ c, p c = true → ident_cont.has c = true) (i : Nat) :
    identEnd src (sepEnd p src i) = identEnd src i := by
  induction i using sepEnd_induct (src := src) h0 with
  | digit i _ h he ih => rw [he, ih, identEnd_cont (hp _ h)]
  | under i _ _ h1 h2 he ih =>
    rw [he, ih, identEnd_cont (i := i) (by rw [h1]; decide), identEnd_cont (hp _ h2)]
  | stop i _ _ he => rw [he]

/-- Is there a `_` in `a..b`? -/
def hasSep (src : List U8) (a b : Nat) : Bool := (List.range' a (b - a)).any fun i => byteAt src i == 95#u8

theorem hasSep_eq {a b : Nat} :
    hasSep src a b = (decide (a < b) && (byteAt src a == 95#u8 || hasSep src (a + 1) b)) := by
  unfold hasSep
  by_cases h : a < b
  · rw [show b - a = (b - (a + 1)) + 1 by omega, List.range'_succ]; simp [h]
  · rw [show b - a = 0 by omega]; simp [h]

/-! ### The table's automaton in a run of digits -/

theorem dec_zero : decdigit.has 0#u8 = false := by decide

theorem dec_cont : ∀ c, decdigit.has c = true → ident_cont.has c = true := by each_byte

theorem dec_under : decdigit.has 95#u8 = false := by decide

/-- Where the {decinteger} that has begun ends, `i` being after its first digit. -/
local notation "decEnd" => sepEnd decdigit.has

theorem Q.at_digits (p : Part) (sep : Bool) (i : Nat) :
    (Q.digits p sep).at src i =
      (Q.digits p (sep || hasSep src i (decEnd src i))).at src (decEnd src i) := by
  induction i using sepEnd_induct (src := src) dec_zero generalizing sep with
  | digit i _ h he ih =>
    have hn : (Q.digits p sep).next (byteAt src i) = some (.digits p sep) := by
      simp [Q.next, Q.next.digits, h]
    have hne : (byteAt src i == 95#u8) = false := by
      rw [beq_eq_false_iff_ne]; intro e; rw [e] at h; exact absurd h (by decide)
    have := le_sepEnd decdigit.has src (i + 1)
    rw [Q.at_eq, hn, he]
    simp only
    rw [ih sep, hasSep_eq (a := i), hne]
    simp [show i < sepEnd decdigit.has src (i + 1) by omega]
  | under i _ h h1 h2 he ih =>
    have hn : (Q.digits p sep).next (byteAt src i) = some (.under p) := by
      simp [Q.next, Q.next.digits, h1, dec_under]
    have hn' : (Q.under p).next (byteAt src (i + 1)) = some (.digits p true) := by
      simp [Q.next, h2]
    have := le_sepEnd decdigit.has src (i + 2)
    rw [Q.at_eq, hn, he]
    simp only
    rw [Q.at_eq, hn']
    simp only
    rw [ih true, hasSep_eq (a := i), h1]
    simp [show i < sepEnd decdigit.has src (i + 2) by omega]
  | stop i _ _ he => rw [he, hasSep_eq]; simp

/-! ### Scores

Of two matches flex takes the longer one, and of two as long the one whose rule
comes first. That is the one with the larger score. -/

/-- The score of a match of `rule` that ends at `e`. -/
def score (rule e : Nat) : Nat := 64 * e + (63 - rule)

theorem score_inj {k k' e e' : Nat} (h : k < 64) (h' : k' < 64) (he : score k e = score k' e') :
    k = k' ∧ e = e' := by unfold score at he; omega

/-- The score of the match that wins from the state `q` at `i`. -/
def Q.best (q : Q) (src : List U8) (i : Nat) : Nat := score (q.at src i).1 (q.at src i).2

theorem start_cont : ∀ c, ident_start.has c = true → ident_cont.has c = true := by each_byte

theorem cont_iff : ∀ c, ident_cont.has c =
    (ident_start.has c || decdigit.has c || c == 36#u8) := by each_byte

theorem Q.at_junk (p : Part) (i : Nat) : (Q.junk p).at src i = (p.junk, identEnd src i) := by
  induction hn : src.length - i using Nat.strongRecOn generalizing i with
  | _ n ih =>
    rw [Q.at_eq, identEnd_eq]
    simp only [Q.next]
    by_cases h : ident_cont.has (byteAt src i) = true
    · have := lt_of_byteAt_ne (l := src) (i := i)
        (by rintro e; rw [e, cont_zero] at h; cases h)
      simp only [h, ite_true]
      exact ih _ (by omega) (i + 1) rfl
    · simp [h, Q.rule]

theorem Q.at_under (p : Part) {i : Nat} (h : decdigit.has (byteAt src i) = false) :
    (Q.under p).at src i = (p.junk, identEnd src i) := by
  rw [Q.at_eq, identEnd_eq]
  simp only [Q.next, h, Bool.false_eq_true, ite_false]
  by_cases h : ident_cont.has (byteAt src i) = true
  · simp [h, Q.at_junk]
  · simp [h, Q.rule]

/-- After an `e` a `$` too goes on with the junk. -/
def Part.afterE (p : Part) : Bool := p == .expInt || p == .expFrac

/-- The end of a run of digits, where nothing but junk can follow. -/
theorem best_digits (p : Part) (sep : Bool) {i : Nat}
    (h1 : decdigit.has (byteAt src i) = false)
    (h2 : ¬ (byteAt src i = 95#u8 ∧ decdigit.has (byteAt src (i + 1)) = true))
    (h3 : ¬ (p = .int ∧ byteAt src i = 46#u8))
    (h4 : ¬ ((p = .int ∨ p = .frac) ∧ (byteAt src i = 101#u8 ∨ byteAt src i = 69#u8))) :
    (Q.digits p sep).best src i = max (score p.rule i)
      (if ident_start.has (byteAt src i) || sep || p.afterE then score p.junk (identEnd src i)
        else 0) := by
  have hr : p.rule < p.junk ∧ p.junk < 64 := by cases p <;> decide
  unfold Q.best
  have h3' : (p == .int && byteAt src i == 46#u8) = false := by
    rw [Bool.eq_false_iff]; simpa using h3
  have h4' : ((p == .int || p == .frac) &&
      (byteAt src i == 101#u8 || byteAt src i == 69#u8)) = false := by
    rw [Bool.eq_false_iff]; simpa using h4
  rw [Q.at_eq]
  simp only [Q.next, Q.next.digits, h1, h3', h4', Bool.false_eq_true, ite_false]
  by_cases h95 : byteAt src i = 95#u8
  · have h2 : decdigit.has (byteAt src (i + 1)) = false := by
      rw [Bool.eq_false_iff]; exact fun h => h2 ⟨h95, h⟩
    have hs : ident_start.has (byteAt src i) = true := by rw [h95]; decide
    have := le_identEnd src (i + 1)
    simp only [h95, beq_self_eq_true, ite_true, Q.at_under p h2]
    rw [← h95, hs, identEnd_cont (start_cont _ hs)]
    simp only [Bool.true_or, ite_true]
    unfold score; omega
  · simp only [beq_iff_eq, h95, ite_false]
    by_cases hs : ident_start.has (byteAt src i) = true
    · have := le_identEnd src (i + 1)
      simp only [hs, ite_true, Q.at_junk, identEnd_cont (start_cont _ hs), Bool.true_or]
      unfold score; omega
    · simp only [hs, Bool.false_eq_true, ite_false, Bool.false_or]
      by_cases h36 : byteAt src i = 36#u8
      · have hc : ident_cont.has (byteAt src i) = true := by rw [h36]; decide
        have := le_identEnd src (i + 1)
        rw [identEnd_cont hc]
        cases p <;> cases sep <;>
          simp only [h36, ite_true, Part.dollar, Part.afterE, Q.at_junk, Q.rule, Part.junk, Part.rule] at hr ⊢ <;>
          simp +decide only [ite_true, ite_false] <;> unfold score <;> omega
      · have hc : ident_cont.has (byteAt src i) = false := by
          rw [cont_iff, h1]; simp [hs, h36]
        rw [identEnd_stop hc]
        simp only [h36, ite_false, Q.rule]
        unfold score
        split <;> omega

/-- Junk after the digits `a..b`: `numbers::junk_end`, with the junk rule `k`. -/
def junkScore (src : List U8) (a b k : Nat) : Nat :=
  if ident_start.has (byteAt src b) || hasSep src a b then score k (identEnd src b) else 0

/-- {real}, {realfail} and {real_junk}, `x` being where the `e` has to be. -/
def expScore (src : List U8) (x : Nat) : Nat :=
  if byteAt src x = 101#u8 ∨ byteAt src x = 69#u8 then
    let signed := byteAt src (x + 1) = 43#u8 ∨ byteAt src (x + 1) = 45#u8
    let y := if signed then x + 2 else x + 1
    max (if decdigit.has (byteAt src y) then
        max (score 34 (decEnd src (y + 1))) (junkScore src y (decEnd src (y + 1)) 38) else 0)
      (if signed then score 35 (x + 2) else 0)
  else 0

/-- A digit is no `_`. -/
theorem hasSep_digit {a b : Nat} (h : decdigit.has (byteAt src a) = true) (hb : a < b) :
    hasSep src a b = hasSep src (a + 1) b := by
  have hne : (byteAt src a == 95#u8) = false := by
    rw [beq_eq_false_iff_ne]; intro e; rw [e, dec_under] at h; cases h
  rw [hasSep_eq, hne]; simp [hb]

theorem hasSep_self (a : Nat) : hasSep src a a = false := by rw [hasSep_eq]; simp

theorem e_facts {c : U8} (h : c = 101#u8 ∨ c = 69#u8) :
    ident_start.has c = true ∧ ident_cont.has c = true ∧ decdigit.has c = false ∧
      (c == 101#u8 || c == 69#u8) = true ∧ c ≠ 95#u8 ∧ c ≠ 46#u8 := by
  rcases h with rfl | rfl <;> decide

theorem sign_facts {c : U8} (h : c = 43#u8 ∨ c = 45#u8) :
    ident_cont.has c = false ∧ decdigit.has c = false ∧ (c == 43#u8 || c == 45#u8) = true := by
  rcases h with rfl | rfl <;> decide

/-- After the `e`: what the junk of the number before it gives, and the
exponent. -/
theorem best_exp (frac : Bool) {x : Nat} (hx : byteAt src x = 101#u8 ∨ byteAt src x = 69#u8) :
    (Q.exp frac).best src (x + 1) =
      max (score (if frac then 37 else 36) (identEnd src x)) (expScore src x) := by
  obtain ⟨-, hc, -, -, -, -⟩ := e_facts hx
  rw [identEnd_cont hc, expScore, ite_eq_left hx]
  unfold Q.best
  rw [Q.at_eq]
  simp only [Q.next]
  by_cases hs : byteAt src (x + 1) = 43#u8 ∨ byteAt src (x + 1) = 45#u8
  · obtain ⟨g1, g2, g3⟩ := sign_facts hs
    simp only [g2, g3, hs, Bool.false_eq_true, ite_false, ite_true, identEnd_stop g1]
    rw [Q.at_eq]
    simp only [Q.next]
    by_cases hd : decdigit.has (byteAt src (x + 2)) = true
    · have hle := le_sepEnd decdigit.has src (x + 3)
      obtain ⟨s1, s2⟩ := sepEnd_stop (src := src) dec_zero (x + 3)
      have hb := best_digits .expSign (hasSep src (x + 3) (decEnd src (x + 3))) s1 s2
        (by simp) (by simp)
      unfold Q.best at hb
      simp only [hd, ite_true, Nat.add_assoc, Nat.reduceAdd, Q.at_digits .expSign false (x + 3),
        Bool.false_or, hb]
      rw [junkScore, hasSep_digit hd (by omega)]
      simp only [Part.afterE, Part.rule, Part.junk, Bool.or_false,
        show (Part.expSign == Part.expInt || Part.expSign == Part.expFrac) = false by decide]
      unfold score
      cases frac <;> simp only [Bool.false_eq_true, ite_false, ite_true] <;> split <;> omega
    · simp only [hd, Bool.false_eq_true, ite_false, Q.rule]
      unfold score; cases frac <;> simp only [Bool.false_eq_true, ite_false, ite_true] <;> omega
  · have hs' : (byteAt src (x + 1) == 43#u8 || byteAt src (x + 1) == 45#u8) = false := by
      rw [Bool.eq_false_iff]; simpa using hs
    simp only [hs, hs', Bool.false_eq_true, ite_false]
    by_cases hd : decdigit.has (byteAt src (x + 1)) = true
    · have hle := le_sepEnd decdigit.has src (x + 2)
      obtain ⟨s1, s2⟩ := sepEnd_stop (src := src) dec_zero (x + 2)
      have hb := best_digits (if frac then .expFrac else .expInt)
        (hasSep src (x + 2) (decEnd src (x + 2))) s1 s2
        (by cases frac <;> simp) (by cases frac <;> simp)
      unfold Q.best at hb
      have hj : identEnd src (x + 1) = identEnd src (decEnd src (x + 2)) := by
        rw [identEnd_sepEnd dec_zero dec_cont, identEnd_cont (dec_cont _ hd)]
      have hle' := le_identEnd src (decEnd src (x + 2))
      simp only [hd, ite_true, Nat.add_assoc, Nat.reduceAdd,
        Q.at_digits (if frac then .expFrac else .expInt) false (x + 2), Bool.false_or, hb]
      rw [junkScore, hj]
      have ha : (if frac = true then Part.expFrac else Part.expInt).afterE = true := by
        cases frac <;> decide
      simp only [ha, Bool.or_true, ite_true]
      unfold score
      cases frac <;> simp only [Bool.false_eq_true, ite_false, ite_true, Part.rule, Part.junk] <;>
        split <;> omega
    · simp only [hd, Bool.false_eq_true, ite_false]
      by_cases hc1 : ident_cont.has (byteAt src (x + 1)) = true
      · rw [identEnd_cont hc1]
        cases frac <;> simp [hc1, Q.at_junk, Part.junk]
      · rw [identEnd_stop (by simpa using hc1)]
        cases frac <;> simp [hc1, Q.rule]

theorem expScore_zero {x : Nat} (hx : ¬ (byteAt src x = 101#u8 ∨ byteAt src x = 69#u8)) :
    expScore src x = 0 := by rw [expScore, ite_eq_right hx]

/-- The end of the fraction. -/
theorem best_frac (sep : Bool) {f : Nat} (h1 : decdigit.has (byteAt src f) = false)
    (h2 : ¬ (byteAt src f = 95#u8 ∧ decdigit.has (byteAt src (f + 1)) = true)) :
    (Q.digits .frac sep).best src f = max (score 32 f)
      (max (if ident_start.has (byteAt src f) || sep then score 37 (identEnd src f) else 0)
        (expScore src f)) := by
  by_cases hx : byteAt src f = 101#u8 ∨ byteAt src f = 69#u8
  · obtain ⟨e1, e2, e3, e4, e5, e6⟩ := e_facts hx
    have hn : (Q.digits .frac sep).next (byteAt src f) = some (.exp true) := by
      simp [Q.next, Q.next.digits, e3, e4, e5, show (Part.frac == Part.int) = false by decide]
    have hb := best_exp true hx
    have := le_identEnd src (f + 1)
    unfold Q.best at hb ⊢
    rw [Q.at_eq, hn]
    simp only [hb, e1, Bool.true_or, ite_true, identEnd_cont e2]
    unfold score; omega
  · rw [best_digits .frac sep h1 h2 (by simp) (by simpa using hx), expScore_zero hx]
    simp only [Part.afterE, Part.rule, Part.junk, Bool.or_false,
      show (Part.frac == Part.expInt || Part.frac == Part.expFrac) = false by decide]
    omega

/-- {numeric}, {numericfail}, {numeric_junk} and what an exponent adds, for a
number whose `.` is at `d`. -/
def dotScore (src : List U8) (d : Nat) : Nat :=
  let f := if decdigit.has (byteAt src (d + 1)) then decEnd src (d + 2) else d + 1
  max (score 32 f) (max (if byteAt src (d + 1) = 46#u8 then score 33 (d + 2) else 0)
    (max (junkScore src (d + 1) f 37) (expScore src f)))

theorem best_dot (d : Nat) : Q.dot.best src (d + 1) = dotScore src d := by
  unfold dotScore
  by_cases hd : decdigit.has (byteAt src (d + 1)) = true
  · have hle := le_sepEnd decdigit.has src (d + 2)
    obtain ⟨s1, s2⟩ := sepEnd_stop (src := src) dec_zero (d + 2)
    have hb := best_frac (hasSep src (d + 2) (decEnd src (d + 2))) s1 s2
    have h46 : byteAt src (d + 1) ≠ 46#u8 := by
      intro e; rw [e] at hd; exact absurd hd (by decide)
    unfold Q.best at hb ⊢
    rw [Q.at_eq]
    simp only [Q.next, hd, ite_true, junkScore,
      hasSep_digit hd (show d + 1 < decEnd src (d + 2) by omega)]
    simp only [Nat.add_assoc, Nat.reduceAdd, Q.at_digits .frac false (d + 2), Bool.false_or, hb,
      h46, ite_false]
    omega
  · unfold Q.best
    rw [Q.at_eq]
    simp only [Q.next, hd, Bool.false_eq_true, ite_false, junkScore, hasSep_self, Bool.or_false]
    by_cases h46 : byteAt src (d + 1) = 46#u8
    · rw [h46, expScore_zero (by rw [h46]; decide)]
      simp only [beq_self_eq_true, ite_true, show ident_start.has 46#u8 = false by decide,
        Bool.false_eq_true, ite_false]
      rw [Q.at_eq]
      simp only [Q.next, Q.rule]
      unfold score; omega
    · simp only [beq_iff_eq, h46, ite_false]
      by_cases hx : byteAt src (d + 1) = 101#u8 ∨ byteAt src (d + 1) = 69#u8
      · obtain ⟨e1, e2, e3, e4, e5, e6⟩ := e_facts hx
        have hb := best_exp true hx
        have := le_identEnd src (d + 1 + 1)
        unfold Q.best at hb
        simp only [e4, ite_true, hb, e1, identEnd_cont e2]
        unfold score; omega
      · have hx' : (byteAt src (d + 1) == 101#u8 || byteAt src (d + 1) == 69#u8) = false := by
          rw [Bool.eq_false_iff]; simpa using hx
        rw [expScore_zero hx]
        simp only [hx', Bool.false_eq_true, ite_false]
        by_cases hs : ident_start.has (byteAt src (d + 1)) = true
        · have := le_identEnd src (d + 1 + 1)
          simp only [hs, ite_true, Q.at_junk, identEnd_cont (start_cont _ hs), Part.junk]
          unfold score; omega
        · simp only [hs, Bool.false_eq_true, ite_false, Q.rule]
          omega

/-- The end of the integer part. -/
theorem best_int (sep : Bool) {d : Nat} (h1 : decdigit.has (byteAt src d) = false)
    (h2 : ¬ (byteAt src d = 95#u8 ∧ decdigit.has (byteAt src (d + 1)) = true)) :
    (Q.digits .int sep).best src d = max (score 25 d)
      (max (if ident_start.has (byteAt src d) || sep then score 36 (identEnd src d) else 0)
        (if byteAt src d = 46#u8 then dotScore src d else expScore src d)) := by
  by_cases h46 : byteAt src d = 46#u8
  · have hn : (Q.digits .int sep).next (byteAt src d) = some .dot := by
      rw [h46]; simp [Q.next, Q.next.digits, show decdigit.has 46#u8 = false by decide]
    have hb := best_dot (src := src) d
    have hj : identEnd src d = d := identEnd_stop (by rw [h46]; decide)
    have hl : score 32 (d + 1) ≤ dotScore src d := by
      have := le_sepEnd decdigit.has src (d + 2)
      unfold dotScore score; simp only
      split <;> omega
    unfold Q.best at hb ⊢
    rw [Q.at_eq, hn]
    simp only [hb, h46, ite_true, hj, show ident_start.has 46#u8 = false by decide, Bool.false_or]
    unfold score at hl ⊢
    split <;> omega
  · rw [ite_eq_right h46]
    by_cases hx : byteAt src d = 101#u8 ∨ byteAt src d = 69#u8
    · obtain ⟨e1, e2, e3, e4, e5, e6⟩ := e_facts hx
      have hn : (Q.digits .int sep).next (byteAt src d) = some (.exp false) := by
        simp [Q.next, Q.next.digits, e3, e4, e5, e6, show (Part.int == Part.frac) = false by decide]
      have hb := best_exp false hx
      have := le_identEnd src (d + 1)
      unfold Q.best at hb ⊢
      rw [Q.at_eq, hn]
      simp only [hb, e1, Bool.true_or, ite_true, identEnd_cont e2, Bool.false_eq_true, ite_false]
      unfold score; omega
    · rw [best_digits .int sep h1 h2 (by simpa using h46) (by simpa using hx), expScore_zero hx]
      simp only [Part.afterE, Part.rule, Part.junk, Bool.or_false,
        show (Part.int == Part.expInt || Part.int == Part.expFrac) = false by decide]
      omega

/-! ### `0x`, `0o` and `0b` -/

theorem Radix.digit_zero (r : Radix) : r.digit 0#u8 = false := by cases r <;> decide

theorem Radix.digit_under (r : Radix) : r.digit 95#u8 = false := by cases r <;> decide

theorem Radix.digit_cont (r : Radix) : ∀ c, r.digit c = true → ident_cont.has c = true := by
  cases r <;> each_byte

theorem Q.at_radixDigits (r : Radix) (i : Nat) :
    (Q.radixDigits r).at src i = (Q.radixDigits r).at src (sepEnd r.digit src i) := by
  induction i using sepEnd_induct (src := src) r.digit_zero with
  | digit i _ h he ih => rw [Q.at_eq, he, ← ih]; simp [Q.next, h]
  | under i _ _ h1 h2 he ih =>
    rw [Q.at_eq, he, ← ih, h1]
    simp only [Q.next, r.digit_under, Bool.false_eq_true, ite_false, beq_self_eq_true, ite_true]
    rw [Q.at_eq]; simp [Q.next, h2]
  | stop i _ _ he => rw [he]

/-- The end of the digits. -/
theorem Q.at_radixDigits_end (r : Radix) {e : Nat} (h1 : r.digit (byteAt src e) = false)
    (h2 : ¬ (byteAt src e = 95#u8 ∧ r.digit (byteAt src (e + 1)) = true)) :
    (Q.radixDigits r).at src e =
      if ident_cont.has (byteAt src e) then (36, identEnd src e) else (r.rule, e) := by
  rw [Q.at_eq]
  simp only [Q.next, h1, Bool.false_eq_true, ite_false]
  by_cases h95 : byteAt src e = 95#u8
  · have h2 : r.digit (byteAt src (e + 1)) = false := by
      rw [Bool.eq_false_iff]; exact fun h => h2 ⟨h95, h⟩
    have hc : ident_cont.has (byteAt src e) = true := by rw [h95]; decide
    rw [identEnd_cont hc]
    simp only [h95, beq_self_eq_true, ite_true, show ident_cont.has 95#u8 = true by decide]
    rw [Q.at_eq, identEnd_eq (e + 1)]
    simp only [Q.next, h2, Bool.false_eq_true, ite_false]
    by_cases hc1 : ident_cont.has (byteAt src (e + 1)) = true
    · simp only [hc1, ite_true, Q.at_junk, Part.junk]
    · simp only [hc1, Bool.false_eq_true, ite_false, Q.rule]
  · simp only [beq_iff_eq, h95, ite_false]
    by_cases hc : ident_cont.has (byteAt src e) = true
    · simp [hc, Q.at_junk, Part.junk, identEnd_cont hc]
    · simp [hc, Q.rule]

/-- After `0x`: {hexinteger}, {hexfail} and the {integer_junk} that the `x`
starts. -/
theorem best_radix (r : Radix) (u : Nat) :
    (Q.radix r).best src u =
      max (if u < sepEnd r.digit src u then score r.rule (sepEnd r.digit src u) else 0)
        (max (score r.fail (if byteAt src u = 95#u8 then u + 1 else u))
          (score 36 (identEnd src u))) := by
  have hr : r.rule < r.fail ∧ r.fail < 36 := by cases r <;> decide
  -- With a digit at `j`, all goes as after `0x1`.
  have key : ∀ j, r.digit (byteAt src j) = true →
      sepEnd r.digit src j = sepEnd r.digit src (j + 1) ∧
      score ((Q.radixDigits r).at src (j + 1)).1 ((Q.radixDigits r).at src (j + 1)).2 =
        max (score r.rule (sepEnd r.digit src (j + 1))) (score 36 (identEnd src j)) := by
    intro j hj
    refine ⟨by rw [sepEnd_eq r.digit_zero, ite_eq_left hj], ?_⟩
    obtain ⟨s1, s2⟩ := sepEnd_stop (src := src) r.digit_zero (j + 1)
    have hi : identEnd src j = identEnd src (sepEnd r.digit src (j + 1)) := by
      rw [identEnd_sepEnd r.digit_zero r.digit_cont, identEnd_cont (r.digit_cont _ hj)]
    rw [Q.at_radixDigits, Q.at_radixDigits_end r s1 s2, hi]
    by_cases hc : ident_cont.has (byteAt src (sepEnd r.digit src (j + 1))) = true
    · have := le_identEnd src (sepEnd r.digit src (j + 1) + 1)
      rw [identEnd_cont hc]
      simp only [hc, ite_true]
      unfold score; omega
    · rw [identEnd_stop (by simpa using hc)]
      simp only [hc, Bool.false_eq_true, ite_false]
      unfold score; omega
  unfold Q.best
  rw [Q.at_eq]
  simp only [Q.next]
  by_cases hd : r.digit (byteAt src u) = true
  · obtain ⟨k1, k2⟩ := key u hd
    have h95 : byteAt src u ≠ 95#u8 := by
      intro e; rw [e, r.digit_under] at hd; cases hd
    have := le_sepEnd r.digit src (u + 1)
    simp only [hd, ite_true, k2, k1, h95, ite_false,
      show u < sepEnd r.digit src (u + 1) by omega]
    unfold score; omega
  · simp only [hd, Bool.false_eq_true, ite_false]
    by_cases h95 : byteAt src u = 95#u8
    · have hc : ident_cont.has (byteAt src u) = true := by rw [h95]; decide
      simp only [h95, beq_self_eq_true, ite_true]
      rw [Q.at_eq, identEnd_cont hc]
      simp only [Q.next]
      by_cases hd1 : r.digit (byteAt src (u + 1)) = true
      · obtain ⟨k1, k2⟩ := key (u + 1) hd1
        have he : sepEnd r.digit src u = sepEnd r.digit src (u + 1 + 1) := by
          rw [sepEnd_eq r.digit_zero, ite_eq_right (by simpa using hd), ite_eq_left ⟨h95, hd1⟩]
        have := le_sepEnd r.digit src (u + 1 + 1)
        simp only [hd1, ite_true, k2, he, show u < sepEnd r.digit src (u + 1 + 1) by omega]
        unfold score; omega
      · have he : sepEnd r.digit src u = u := by
          rw [sepEnd_eq r.digit_zero, ite_eq_right (by simpa using hd),
            ite_eq_right (by simp [hd1])]
        simp only [hd1, Bool.false_eq_true, ite_false, he, Nat.lt_irrefl]
        by_cases hc1 : ident_cont.has (byteAt src (u + 1)) = true
        · have := le_identEnd src (u + 1 + 1)
          simp only [hc1, ite_true, Q.at_junk, Part.junk, identEnd_cont hc1]
          unfold score; omega
        · rw [identEnd_stop (by simpa using hc1)]
          simp only [hc1, Bool.false_eq_true, ite_false, Q.rule]
          unfold score; omega
    · have he : sepEnd r.digit src u = u := by
        rw [sepEnd_eq r.digit_zero, ite_eq_right (by simpa using hd), ite_eq_right (by simp [h95])]
      simp only [beq_iff_eq, h95, ite_false, he, Nat.lt_irrefl]
      by_cases hc : ident_cont.has (byteAt src u) = true
      · have := le_identEnd src (u + 1)
        simp only [hc, ite_true, Q.at_junk, Part.junk, identEnd_cont hc]
        unfold score; omega
      · rw [identEnd_stop (by simpa using hc)]
        simp only [hc, Bool.false_eq_true, ite_false, Q.rule]
        unfold score; omega

/-- The base that the letter after a `0` gives. -/
def radixOf (c : U8) : Option Radix :=
  if c = 120#u8 ∨ c = 88#u8 then some .hex
  else if c = 111#u8 ∨ c = 79#u8 then some .oct
  else if c = 98#u8 ∨ c = 66#u8 then some .bin
  else none

theorem radixOf_facts {c : U8} {r : Radix} (h : radixOf c = some r) :
    ident_start.has c = true ∧ ident_cont.has c = true ∧ decdigit.has c = false ∧ c ≠ 95#u8 ∧
      c ≠ 46#u8 ∧ ¬ (c = 101#u8 ∨ c = 69#u8) ∧ Q.next c (.first true) = some (.radix r) := by
  unfold radixOf at h
  split at h
  · next hc => cases h; rcases hc with rfl | rfl <;> decide
  · split at h
    · next hc => cases h; rcases hc with rfl | rfl <;> decide
    · split at h
      · next hc => cases h; rcases hc with rfl | rfl <;> decide
      · cases h

theorem next_first {c : U8} {z : Bool} (h : z = false ∨ radixOf c = none) :
    (Q.first z).next c = (Q.digits .int false).next c := by
  simp only [Q.next]
  rcases h with rfl | h
  · simp
  · unfold radixOf at h
    split at h
    · cases h
    · next h1 =>
      split at h
      · cases h
      · next h2 =>
        split at h
        · cases h
        · next h3 => simp [h1, h2, h3]

/-! ### All of it -/

/-- {hexinteger} and {hexfail}, and their likes, for a `0` at `i`. -/
def radixScore (src : List U8) (i : Nat) : Nat :=
  match radixOf (byteAt src (i + 1)) with
  | none => 0
  | some r =>
    max (if i + 2 < sepEnd r.digit src (i + 2) then score r.rule (sepEnd r.digit src (i + 2)) else 0)
      (score r.fail (if byteAt src (i + 2) = 95#u8 then i + 3 else i + 2))

/-- The score of the best match for the number at `i`. -/
def numScore (src : List U8) (i : Nat) : Nat :=
  if decdigit.has (byteAt src i) then
    let d := decEnd src (i + 1)
    max (score 25 d) (max (if byteAt src i = 48#u8 then radixScore src i else 0)
      (max (junkScore src i d 36)
        (if byteAt src d = 46#u8 then dotScore src d else expScore src d)))
  else
    let f := decEnd src (i + 2)
    max (score 32 f) (max (junkScore src (i + 1) f 37) (expScore src f))

theorem best_first {i : Nat} (h : decdigit.has (byteAt src i) = true) :
    (Q.first (byteAt src i == 48#u8)).best src (i + 1) = numScore src i := by
  unfold numScore
  simp only [h, ite_true]
  -- Without a base
  have plain : ((byteAt src i == 48#u8) = false ∨ radixOf (byteAt src (i + 1)) = none) →
      (Q.first (byteAt src i == 48#u8)).best src (i + 1) =
        max (score 25 (decEnd src (i + 1))) (max 0 (max (junkScore src i (decEnd src (i + 1)) 36)
        (if byteAt src (decEnd src (i + 1)) = 46#u8 then dotScore src (decEnd src (i + 1))
          else expScore src (decEnd src (i + 1))))) := by
    intro hr
    have hle := le_sepEnd decdigit.has src (i + 1)
    obtain ⟨s1, s2⟩ := sepEnd_stop (src := src) dec_zero (i + 1)
    have hb := best_int (hasSep src (i + 1) (decEnd src (i + 1))) s1 s2
    have hq : (Q.first (byteAt src i == 48#u8)).at src (i + 1) =
        (Q.digits .int false).at src (i + 1) := by
      rw [Q.at_eq, next_first hr, Q.at_eq (.digits .int false)]; rfl
    unfold Q.best at hb ⊢
    rw [hq, Q.at_digits, Bool.false_or, hb, junkScore,
      hasSep_digit h (show i < decEnd src (i + 1) by omega)]
    omega
  by_cases hz : byteAt src i = 48#u8
  · cases hr : radixOf (byteAt src (i + 1)) with
    | none => rw [plain (.inr hr)]; simp [hz, radixScore, hr]
    | some r =>
      obtain ⟨f1, f2, f3, f4, f5, f6, f7⟩ := radixOf_facts hr
      have hd : decEnd src (i + 1) = i + 1 := by
        rw [sepEnd_eq dec_zero, ite_eq_right (by simp [f3]), ite_eq_right (by simp [f4])]
      have hb := best_radix (src := src) r (i + 2)
      have hf : r.fail < 64 := by cases r <;> decide
      unfold Q.best at hb ⊢
      rw [Q.at_eq, hz]
      simp only [beq_self_eq_true, f7]
      rw [hb, hd, ite_eq_right f5, expScore_zero f6, junkScore, f1, radixScore, hr,
        identEnd_cont f2]
      have hl : i + 2 ≤ if byteAt src (i + 2) = 95#u8 then i + 3 else i + 2 := by split <;> omega
      simp only [ite_true, Bool.true_or, Nat.add_assoc, Nat.reduceAdd]
      clear hb
      unfold score; split <;> omega
  · rw [plain (.inl (by simpa using hz)), ite_eq_right hz]

theorem best_point {i : Nat} (h : decdigit.has (byteAt src i) = false)
    (h1 : decdigit.has (byteAt src (i + 1)) = true) :
    (Q.digits .frac false).best src (i + 2) = numScore src i := by
  unfold numScore
  simp only [h, Bool.false_eq_true, ite_false]
  have hle := le_sepEnd decdigit.has src (i + 2)
  obtain ⟨s1, s2⟩ := sepEnd_stop (src := src) dec_zero (i + 2)
  have hb := best_frac (hasSep src (i + 2) (decEnd src (i + 2))) s1 s2
  unfold Q.best at hb ⊢
  rw [Q.at_digits, Bool.false_or, hb, junkScore,
    hasSep_digit h1 (show i + 1 < decEnd src (i + 2) by omega)]

theorem Q.rule_bounds (q : Q) : 25 ≤ q.rule ∧ q.rule ≤ 38 := by
  have : (Q.all.all fun q => 25 ≤ q.rule ∧ q.rule ≤ 38) = true := by decide
  simpa using List.all_eq_true.1 this q q.mem_all

theorem Q.run_bounds (q : Q) (n : Nat) (w : List U8) :
    25 ≤ (q.run n w).1 ∧ (q.run n w).1 ≤ 38 ∧ n ≤ (q.run n w).2 := by
  induction w generalizing q n with
  | nil => exact ⟨q.rule_bounds.1, q.rule_bounds.2, Nat.le_refl _⟩
  | cons c w ih =>
    rw [Q.run]
    cases q.next c with
    | none => exact ⟨q.rule_bounds.1, q.rule_bounds.2, Nat.le_refl _⟩
    | some q' =>
      obtain ⟨h1, h2, h3⟩ := ih q' (n + 1)
      exact ⟨h1, h2, by simp only; omega⟩

/-- What flex chooses at a number: the match with the best score. -/
theorem choice_number {i : Nat}
    (h : decdigit.has (byteAt src i) = true ∨
      byteAt src i = 46#u8 ∧ decdigit.has (byteAt src (i + 1)) = true) :
    ∃ k e, choice .initial src i = some (k, e - i) ∧ i < e ∧ 25 ≤ k ∧ k ≤ 38 ∧
      score k e = numScore src i := by
  have key := first_digit
  simp only [List.all_eq_true] at key
  have hstart : choice .initial src i =
      scan (Start.initial.after []).norm none 0 (src.drop i) := by rw [scan_norm]; rfl
  have hne : ∀ {c : U8}, decdigit.has c = true → c ≠ 0#u8 := by
    rintro c hc rfl; rw [dec_zero] at hc; cases hc
  -- From a state of the table to the claim
  have done : ∀ (q : Q) (n : Nat), 0 < n →
      choice .initial src i = some (q.run n (src.drop (i + n))) →
      q.best src (i + n) = numScore src i →
      ∃ k e, choice .initial src i = some (k, e - i) ∧ i < e ∧ 25 ≤ k ∧ k ≤ 38 ∧
        score k e = numScore src i := by
    intro q n hn hc hb
    obtain ⟨b1, b2, b3⟩ := q.run_bounds n (src.drop (i + n))
    refine ⟨(q.run n (src.drop (i + n))).1, i + (q.run n (src.drop (i + n))).2, ?_, by omega,
      b1, b2, ?_⟩
    · rw [hc, Nat.add_sub_cancel_left]
    · rw [← hb, Q.best, Q.at, Q.run_add]
  rcases h with h | ⟨h, h1⟩
  · have hlt := lt_of_byteAt_ne (hne h)
    have k := key (byteAt src i).val (by simp [List.mem_range]; scalar_tac)
    rw [Classes.ofNat_val, h] at k
    simp only [Bool.not_true, Bool.false_or, Bool.and_eq_true, beq_iff_eq] at k
    refine done (.first (byteAt src i == 48#u8)) 1 (by omega) ?_ (best_first h)
    have hz : ((byteAt src i).val == 48) = (byteAt src i == 48#u8) := by
      rw [Bool.eq_iff_iff]; simp only [beq_iff_eq]; exact val_eq (b := 48#u8)
    rw [hstart, scan_byte_in hlt, ← scan_norm, k.1, hz, scan_alive]
  · have hlt : i < src.length := lt_of_byteAt_ne (by rw [h]; decide)
    have hlt1 := lt_of_byteAt_ne (hne h1)
    have k := key (byteAt src (i + 1)).val (by simp [List.mem_range]; scalar_tac)
    rw [Classes.ofNat_val, h1] at k
    simp only [Bool.not_true, Bool.false_or, Bool.and_eq_true, beq_iff_eq] at k
    refine done (.digits .frac false) 2 (by omega) ?_ (best_point (by rw [h]; decide) h1)
    rw [hstart, scan_byte_in hlt, ← scan_norm, h, scan_byte_in hlt1, ← scan_norm]
    have := k.2
    rw [show (46#u8).val = 46 from rfl, this, scan_alive]

end ScanL.Numbers
