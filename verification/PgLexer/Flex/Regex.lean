/-
Regular expressions over bytes, and how flex chooses a rule.

`Re.Matches` says what a pattern matches; it is the definition to read.
Everything else computes it: `Re.der` is Brzozowski's derivative, `Re.longest`
runs a pattern over an input, and `choose` picks flex's rule. Each has a
theorem that ties it to `Re.Matches`.
-/
import Aeneas
open Aeneas Aeneas.Std

namespace Flex

/-- A flex pattern. A class is a list of ranges of bytes, or, when `neg`
holds, the bytes outside them. -/
inductive Re where
  | empty
  | eps
  | cls (neg : Bool) (ranges : List (Nat × Nat))
  | seq (a b : Re)
  | alt (a b : Re)
  | star (a : Re)
  deriving DecidableEq, Repr, Inhabited

/-- Is the byte `c` in the class? -/
def inCls (neg : Bool) (ranges : List (Nat × Nat)) (c : Nat) : Bool :=
  (ranges.any fun r => Nat.ble r.1 c && Nat.ble c r.2) != neg

/-- `r.Matches w`: the pattern `r` matches exactly the bytes `w`. -/
inductive Re.Matches : Re → List U8 → Prop
  | eps : Matches .eps []
  | cls {neg ranges} {c : U8} : inCls neg ranges c.val = true → Matches (.cls neg ranges) [c]
  | seq {a b u v} : Matches a u → Matches b v → Matches (.seq a b) (u ++ v)
  | altL {a b u} : Matches a u → Matches (.alt a b) u
  | altR {a b u} : Matches b u → Matches (.alt a b) u
  | starNil {a} : Matches (.star a) []
  | starCons {a u v} : Matches a u → Matches (.star a) v → Matches (.star a) (u ++ v)

namespace Re

/-! ### Reading a match off the shape of the pattern -/

@[simp] theorem matches_empty {w} : ¬ Matches .empty w := by intro h; cases h

@[simp] theorem matches_eps {w} : Matches .eps w ↔ w = [] :=
  ⟨fun h => by cases h; rfl, fun h => h ▸ .eps⟩

@[simp] theorem matches_cls {neg ranges w} :
    Matches (.cls neg ranges) w ↔ ∃ c : U8, w = [c] ∧ inCls neg ranges c.val = true :=
  ⟨fun h => by cases h with | cls hc => exact ⟨_, rfl, hc⟩,
   fun ⟨_, hw, hc⟩ => hw ▸ .cls hc⟩

theorem matches_seq {a b w} :
    Matches (.seq a b) w ↔ ∃ u v, w = u ++ v ∧ Matches a u ∧ Matches b v :=
  ⟨fun h => by cases h with | seq ha hb => exact ⟨_, _, rfl, ha, hb⟩,
   fun ⟨_, _, hw, ha, hb⟩ => hw ▸ .seq ha hb⟩

@[simp] theorem matches_alt {a b w} : Matches (.alt a b) w ↔ Matches a w ∨ Matches b w :=
  ⟨fun h => by cases h with
    | altL h => exact .inl h
    | altR h => exact .inr h,
   fun h => h.elim .altL .altR⟩

theorem matches_star {a w} :
    Matches (.star a) w ↔
      w = [] ∨ ∃ u v, u ≠ [] ∧ w = u ++ v ∧ Matches a u ∧ Matches (.star a) v := by
  constructor
  · intro h
    generalize hr : Re.star a = r at h
    induction h with
    | starNil => exact .inl rfl
    | @starCons a' u v hu hv _ ihv =>
      cases hr
      by_cases hu0 : u = []
      · subst hu0; simpa using ihv rfl
      · exact .inr ⟨u, v, hu0, rfl, hu, hv⟩
    | _ => cases hr
  · rintro (rfl | ⟨u, v, _, rfl, hu, hv⟩)
    · exact .starNil
    · exact .starCons hu hv

/-! ### Derivatives -/

/-- Does the pattern match the empty string? -/
def nullable : Re → Bool
  | .empty => false
  | .eps => true
  | .cls _ _ => false
  | .seq a b => a.nullable && b.nullable
  | .alt a b => a.nullable || b.nullable
  | .star _ => true

/-- `seq`, simplified. -/
def mkSeq : Re → Re → Re
  | .empty, _ => .empty
  | .eps, b => b
  | a, b => .seq a b

/-- Is `a` one of the alternatives of `b`? -/
def hasAlt (a : Re) : Re → Bool
  | .alt b c => decide (a = b) || a.hasAlt c
  | b => decide (a = b)

/-- `alt`, simplified. No alternative comes twice, or the derivatives of a
pattern such as `(a+|b[ab]*)*` would grow with every byte. -/
def mkAlt : Re → Re → Re
  | .empty, b => b
  | .alt a a', b => mkAlt a (mkAlt a' b)
  | a, .empty => a
  | a, b => if a.hasAlt b then b else .alt a b

/-- What is left of `r` to match after the byte `c`. -/
def der (c : Nat) : Re → Re
  | .empty => .empty
  | .eps => .empty
  | .cls neg ranges => if inCls neg ranges c then .eps else .empty
  | .seq a b => if a.nullable then mkAlt (mkSeq (a.der c) b) (b.der c) else mkSeq (a.der c) b
  | .alt a b => mkAlt (a.der c) (b.der c)
  | .star a => mkSeq (a.der c) (.star a)

theorem nullable_iff (r : Re) : r.nullable = true ↔ r.Matches [] := by
  induction r with
  | empty => simp [nullable]
  | eps => simp [nullable]
  | cls n rs => simp [nullable]
  | seq a b iha ihb =>
    simp only [nullable, Bool.and_eq_true, iha, ihb, matches_seq]
    constructor
    · rintro ⟨ha, hb⟩; exact ⟨[], [], rfl, ha, hb⟩
    · rintro ⟨u, v, h, ha, hb⟩
      obtain ⟨rfl, rfl⟩ := List.append_eq_nil_iff.mp h.symm
      exact ⟨ha, hb⟩
  | alt a b iha ihb => simp [nullable, iha, ihb]
  | star a => exact ⟨fun _ => .starNil, fun _ => rfl⟩

theorem matches_mkSeq {a b w} : Matches (mkSeq a b) w ↔ Matches (.seq a b) w := by
  unfold mkSeq
  split
  · simp [matches_seq]
  · simp [matches_seq]
  · rfl

theorem matches_of_hasAlt {a b w} (h : a.hasAlt b = true) (ha : Matches a w) : Matches b w := by
  induction b with
  | alt b c _ ihc =>
    simp only [hasAlt, Bool.or_eq_true, decide_eq_true_iff] at h
    rcases h with rfl | h
    · exact .altL ha
    · exact .altR (ihc h)
  | _ => simp only [hasAlt, decide_eq_true_iff] at h; exact h ▸ ha

theorem matches_mkAlt {a b w} : Matches (mkAlt a b) w ↔ Matches (.alt a b) w := by
  induction a generalizing b with
  | empty => simp [mkAlt]
  | alt a a' iha iha' => simp only [mkAlt, iha, iha', matches_alt, or_assoc]
  | _ =>
    unfold mkAlt
    split
    all_goals first
      | (simp; done)
      | (rename_i h; cases h)
      | (split
         · next h =>
            simp only [matches_alt]
            exact ⟨.inr, fun h' => h'.elim (matches_of_hasAlt h) id⟩
         · rfl)

/-- The derivative does what its name says. -/
theorem matches_der (r : Re) (c : U8) (w : List U8) :
    Matches (r.der c.val) w ↔ Matches r (c :: w) := by
  induction r generalizing w with
  | empty => simp [der]
  | eps => simp [der]
  | cls n rs =>
    simp only [der, matches_cls]
    constructor
    · split
      · next h => intro hw; exact ⟨c, by simp [matches_eps.mp hw], h⟩
      · intro hw; exact absurd hw matches_empty
    · rintro ⟨c', hw, hc⟩
      obtain ⟨rfl, rfl⟩ := List.cons.inj hw
      simp [hc]
  | seq a b iha ihb =>
    have key : Matches (.seq (a.der c.val) b) w ↔
        ∃ u v, w = u ++ v ∧ Matches a (c :: u) ∧ Matches b v := by
      simp [matches_seq, iha]
    simp only [der]
    constructor
    · intro h
      split at h
      · next hn =>
        rw [matches_mkAlt, matches_alt, matches_mkSeq, key, ihb] at h
        rcases h with ⟨u, v, rfl, ha, hb⟩ | hb
        · exact .seq (u := c :: u) ha hb
        · exact .seq (u := []) ((nullable_iff a).mp hn) hb
      · rw [matches_mkSeq, key] at h
        obtain ⟨u, v, rfl, ha, hb⟩ := h
        exact .seq (u := c :: u) ha hb
    · intro h
      obtain ⟨u, v, hw, ha, hb⟩ := matches_seq.mp h
      cases u with
      | nil =>
        have hn := (nullable_iff a).mpr ha
        simp only [hn, ite_true, matches_mkAlt, matches_alt, ihb]
        exact .inr (by simpa [hw] using hb)
      | cons c' u =>
        obtain ⟨rfl, rfl⟩ := List.cons.inj hw
        have := key.mpr ⟨u, v, rfl, ha, hb⟩
        split
        · simp only [matches_mkAlt, matches_alt, matches_mkSeq]; exact .inl this
        · simp only [matches_mkSeq]; exact this
  | alt a b iha ihb => simp [der, matches_mkAlt, iha, ihb]
  | star a iha =>
    simp only [der, matches_mkSeq]
    constructor
    · intro h
      obtain ⟨u, v, rfl, ha, hs⟩ := matches_seq.mp h
      exact .starCons (u := c :: u) ((iha u).mp ha) hs
    · intro h
      rcases matches_star.mp h with h | ⟨u, v, hu, hw, ha, hs⟩
      · cases h
      · cases u with
        | nil => exact absurd rfl hu
        | cons c' u =>
          obtain ⟨rfl, rfl⟩ := List.cons.inj hw
          exact .seq ((iha u).mpr ha) hs

/-- The derivative of `r` by the bytes `w`, one after the other. -/
def ders (r : Re) (w : List U8) : Re := w.foldl (fun r c => r.der c.val) r

@[simp] theorem ders_nil (r : Re) : r.ders [] = r := rfl
@[simp] theorem ders_cons (r : Re) (c : U8) (w) : r.ders (c :: w) = (r.der c.val).ders w := rfl
theorem ders_append (r : Re) (u v) : r.ders (u ++ v) = (r.ders u).ders v := by
  simp [ders, List.foldl_append]

theorem matches_ders (r : Re) (u v : List U8) :
    Matches (r.ders u) v ↔ Matches r (u ++ v) := by
  induction u generalizing r with
  | nil => simp
  | cons c u ih => simp [ih, matches_der]

theorem matches_iff_nullable_ders (r : Re) (w : List U8) :
    Matches r w ↔ (r.ders w).nullable = true := by
  rw [nullable_iff, matches_ders, List.append_nil]

/-! ### The longest match of one pattern -/

/-- `r.Longest w n`: of the prefixes of `w` that `r` matches, the longest has
`n` bytes. -/
def Longest (r : Re) (w : List U8) (n : Nat) : Prop :=
  n ≤ w.length ∧ r.Matches (w.take n) ∧
    ∀ m, n < m → m ≤ w.length → ¬ r.Matches (w.take m)

/-- `r` matches no prefix of `w`, not even the empty one. -/
def NoMatch (r : Re) (w : List U8) : Prop := ∀ m, m ≤ w.length → ¬ r.Matches (w.take m)

/-- The length of the longest prefix of `w` that `r` matches. -/
def longest (r : Re) : List U8 → Option Nat
  | [] => if r.nullable then some 0 else none
  | c :: w =>
    match (r.der c.val).longest w with
    | some n => some (n + 1)
    | none => if r.nullable then some 0 else none

theorem longest_spec (r : Re) (w : List U8) :
    match r.longest w with
    | some n => r.Longest w n
    | none => r.NoMatch w := by
  induction w generalizing r with
  | nil =>
    unfold longest
    by_cases h : r.nullable = true
    · simp only [h, ite_true]
      exact ⟨le_refl _, (nullable_iff r).mp h, fun m h1 h2 => absurd h1 (by simp at h2; simp [h2])⟩
    · simp only [h]
      intro m _; simpa using fun h' => h ((nullable_iff r).mpr h')
  | cons c w ih =>
    unfold longest
    have := ih (r.der c.val)
    split at this
    · obtain ⟨h1, h2, h3⟩ := this
      refine ⟨by simpa using h1, by simpa [matches_der] using h2, fun m hm1 hm2 => ?_⟩
      cases m with
      | zero => exact absurd hm1 (Nat.not_lt_zero _)
      | succ m =>
        have := h3 m (Nat.lt_of_succ_lt_succ hm1) (by simpa using hm2)
        simpa [matches_der] using this
    · have hsucc : ∀ m, m + 1 ≤ (c :: w).length → ¬ r.Matches ((c :: w).take (m + 1)) := by
        intro m hm
        simpa [matches_der] using this m (by simpa using hm)
      by_cases h : r.nullable = true
      · rw [ite_eq_left h]
        refine ⟨Nat.zero_le _, by simpa using (nullable_iff r).mp h, fun m hm1 hm2 => ?_⟩
        cases m with
        | zero => exact absurd hm1 (Nat.not_lt_zero _)
        | succ m => exact hsucc m hm2
      · rw [ite_eq_right h]
        intro m hm
        cases m with
        | zero => simpa using fun h' => h ((nullable_iff r).mpr h')
        | succ m => exact hsucc m hm

theorem Longest.unique {r : Re} {w n m} (h1 : r.Longest w n) (h2 : r.Longest w m) : n = m := by
  rcases Nat.lt_trichotomy n m with h | h | h
  · exact absurd h2.2.1 (h1.2.2 m h h2.1)
  · exact h
  · exact absurd h1.2.1 (h2.2.2 n h h1.1)

theorem longest_eq_some {r : Re} {w n} : r.longest w = some n ↔ r.Longest w n := by
  have := longest_spec r w
  constructor
  · intro h; simpa [h] using this
  · intro h
    split at this
    · next m hm => rw [hm, this.unique h]
    · exact absurd h.2.1 (this n h.1)

theorem longest_eq_none {r : Re} {w} : r.longest w = none ↔ r.NoMatch w := by
  have := longest_spec r w
  constructor
  · intro h; simpa [h] using this
  · intro h
    split at this
    · next m hm => exact absurd this.2.1 (h m this.1)
    · next hm => exact hm

end Re

/-! ### The rule that flex runs -/

/-- Flex's choice among `rules` on the input `w`: rule `k` matches `n` bytes,
no rule matches more, and no rule before `k` matches as many. -/
def Chosen (rules : List Re) (w : List U8) (k n : Nat) : Prop :=
  (∃ r, rules[k]? = some r ∧ r.Longest w n) ∧
  ∀ j r m, rules[j]? = some r → r.Longest w m → m < n ∨ (m = n ∧ k ≤ j)

theorem Chosen.unique {rules w k n k' n'} (h : Chosen rules w k n) (h' : Chosen rules w k' n') :
    k = k' ∧ n = n' := by
  obtain ⟨⟨r, hr, hl⟩, hmax⟩ := h
  obtain ⟨⟨r', hr', hl'⟩, hmax'⟩ := h'
  have h1 := hmax k' r' n' hr' hl'
  have h2 := hmax' k r n hr hl
  constructor
  · rcases h1 with h1 | ⟨h1, h1'⟩ <;> rcases h2 with h2 | ⟨h2, h2'⟩ <;> omega
  · rcases h1 with h1 | ⟨h1, h1'⟩ <;> rcases h2 with h2 | ⟨h2, h2'⟩ <;> omega

/-- The better of two matches `(rule, length)`, where `a`'s rule comes first. -/
def better : Option (Nat × Nat) → Option (Nat × Nat) → Option (Nat × Nat)
  | none, b => b
  | a, none => a
  | some (i, n), some (j, m) => if n < m then some (j, m) else some (i, n)

/-- Compute flex's choice, the rules numbered from `k`. -/
def chooseFrom (w : List U8) : Nat → List Re → Option (Nat × Nat)
  | _, [] => none
  | k, r :: rules => better ((r.longest w).map (k, ·)) (chooseFrom w (k + 1) rules)

/-- Compute flex's choice: the rule's number and the length of its match. -/
def choose (rules : List Re) (w : List U8) : Option (Nat × Nat) := chooseFrom w 0 rules

theorem chooseFrom_spec (w : List U8) (rules : List Re) (k0 : Nat) :
    match chooseFrom w k0 rules with
    | some (k, n) => ∃ i, k = k0 + i ∧ Chosen rules w i n
    | none => ∀ r ∈ rules, r.NoMatch w := by
  induction rules generalizing k0 with
  | nil => simp [chooseFrom]
  | cons r rules ih =>
    have ih := ih (k0 + 1)
    unfold chooseFrom
    -- What the rest of the rules give, renumbered.
    cases hr : r.longest w with
    | none =>
      have hrn := Re.longest_eq_none.mp hr
      simp only [Option.map_none, better]
      cases hc : chooseFrom w (k0 + 1) rules with
      | none =>
        rw [hc] at ih
        intro r' hr'
        rcases List.mem_cons.mp hr' with rfl | h
        · exact hrn
        · exact ih r' h
      | some p =>
        obtain ⟨k, n⟩ := p
        rw [hc] at ih
        obtain ⟨i, rfl, ⟨r1, h1, h2⟩, hmax⟩ := ih
        refine ⟨i + 1, by omega, ⟨r1, by simpa using h1, h2⟩, ?_⟩
        intro j r' m hj hm
        cases j with
        | zero =>
          simp only [List.getElem?_cons_zero, Option.some.injEq] at hj
          subst hj; exact absurd hm.2.1 (hrn m hm.1)
        | succ j =>
          rcases hmax j r' m (by simpa using hj) hm with h | ⟨h, h'⟩
          · exact .inl h
          · exact .inr ⟨h, by omega⟩
    | some n0 =>
      have hrl := Re.longest_eq_some.mp hr
      simp only [Option.map_some]
      cases hc : chooseFrom w (k0 + 1) rules with
      | none =>
        rw [hc] at ih
        simp only [better]
        refine ⟨0, rfl, ⟨r, rfl, hrl⟩, ?_⟩
        intro j r' m hj hm
        cases j with
        | zero =>
          simp only [List.getElem?_cons_zero, Option.some.injEq] at hj
          subst hj; exact .inr ⟨hm.unique hrl, le_refl _⟩
        | succ j =>
          have : r' ∈ rules := List.mem_of_getElem? (by simpa using hj)
          exact absurd hm.2.1 (ih r' this m hm.1)
      | some p =>
        obtain ⟨k, n⟩ := p
        rw [hc] at ih
        obtain ⟨i, rfl, ⟨r1, h1, h2⟩, hmax⟩ := ih
        simp only [better]
        by_cases hlt : n0 < n
        · rw [ite_eq_left hlt]
          refine ⟨i + 1, by omega, ⟨r1, by simpa using h1, h2⟩, ?_⟩
          intro j r' m hj hm
          cases j with
          | zero =>
            simp only [List.getElem?_cons_zero, Option.some.injEq] at hj
            subst hj; rw [hm.unique hrl]; exact .inl hlt
          | succ j =>
            rcases hmax j r' m (by simpa using hj) hm with h | ⟨h, h'⟩
            · exact .inl h
            · exact .inr ⟨h, by omega⟩
        · rw [ite_eq_right hlt]
          refine ⟨0, rfl, ⟨r, rfl, hrl⟩, ?_⟩
          intro j r' m hj hm
          cases j with
          | zero =>
            simp only [List.getElem?_cons_zero, Option.some.injEq] at hj
            subst hj; exact .inr ⟨hm.unique hrl, le_refl _⟩
          | succ j =>
            rcases hmax j r' m (by simpa using hj) hm with h | ⟨h, _⟩
            · exact .inl (by omega)
            · by_cases hmn : m = n0
              · exact .inr ⟨hmn, Nat.zero_le _⟩
              · exact .inl (by omega)

theorem choose_eq_some {rules : List Re} {w k n} :
    choose rules w = some (k, n) ↔ Chosen rules w k n := by
  have := chooseFrom_spec w rules 0
  unfold choose
  constructor
  · intro h
    rw [h] at this
    obtain ⟨i, hi, hc⟩ := this
    rw [hi, Nat.zero_add]; exact hc
  · intro h
    split at this
    · next k' n' hk =>
      obtain ⟨i, hi, hc⟩ := this
      obtain ⟨rfl, rfl⟩ := hc.unique h
      rw [hk, hi, Nat.zero_add]
    · next hk =>
      obtain ⟨⟨r, hr, hl⟩, _⟩ := h
      exact absurd hl.2.1 (this r (List.mem_of_getElem? hr) n hl.1)

end Flex
