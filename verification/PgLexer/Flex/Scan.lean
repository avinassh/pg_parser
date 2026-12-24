/-
Flex's choice, a byte at a time.

`choose` runs each rule over the input on its own. `scan` runs all of them at
once, as flex's automaton does: it keeps the rules that can still match, each
with what is left of its pattern (`Alive`), and the best match so far. The two
agree (`choose_eq_scan`). Proofs about a loop of the scanner use `scan`: what
the loop has read is one value of `Alive`, and that value stays the same while
the loop goes on.
-/
import PgLexer.Flex.Regex
open Aeneas Aeneas.Std

namespace Flex

/-- The rules that can still match, by number, each with what is left of its
pattern. -/
abbrev Alive := List (Nat × Re)

/-- After one more byte. -/
def Alive.next (c : Nat) (a : Alive) : Alive :=
  a.filterMap fun p => if p.2.der c = .empty then none else some (p.1, p.2.der c)

/-- The first rule that matches what has been read. -/
def Alive.accept : Alive → Option Nat
  | [] => none
  | p :: a => if p.2.nullable then some p.1 else accept a

/-- Run the rules `a` over the input: `n` bytes have been read, and `best` is
the best match among them. -/
def scan (a : Alive) (best : Option (Nat × Nat)) (n : Nat) : List U8 → Option (Nat × Nat)
  | [] => (a.accept.map (·, n)).or best
  | c :: w => scan (a.next c.val) ((a.accept.map (·, n)).or best) (n + 1) w

/-- All the rules, before the first byte. -/
def Alive.init (rules : List Re) : Alive := rules.zipIdx.map fun p => (p.2, p.1)

/-- The best match among the rules `a`, each run on its own. -/
def pick (w : List U8) : Alive → Option (Nat × Nat)
  | [] => none
  | p :: a => better ((p.2.longest w).map (p.1, ·)) (pick w a)

theorem longest_empty (w : List U8) : Re.longest .empty w = none := by
  rw [Re.longest_eq_none]; intro m _; simp

theorem pick_cons (c : U8) (w : List U8) (a : Alive) :
    pick (c :: w) a =
      match pick w (a.next c.val) with
      | some (k, n) => some (k, n + 1)
      | none => a.accept.map (·, 0) := by
  induction a with
  | nil => rfl
  | cons p a ih =>
    obtain ⟨k, r⟩ := p
    simp only [pick, Re.longest, Alive.next, List.filterMap_cons, Alive.accept, ih]
    by_cases he : r.der c.val = .empty
    · -- The rule dies: what it matched so far is 0 bytes, if anything.
      simp only [he, longest_empty, ite_true]
      cases hp : pick w (List.filterMap (fun p => if p.2.der c.val = .empty then none
          else some (p.1, p.2.der c.val)) a) with
      | none =>
        simp only
        by_cases hn : r.nullable = true
        · simp only [hn, ite_true, Option.map_some]
          cases Alive.accept a <;> simp [better]
        · simp [hn, better]
      | some q =>
        obtain ⟨k', n'⟩ := q
        simp only
        by_cases hn : r.nullable = true
        · simp [hn, better]
        · simp [hn, better]
    · simp only [he, ite_false, pick]
      cases hr : (r.der c.val).longest w with
      | none =>
        simp only [Option.map_none, better]
        cases hp : pick w (List.filterMap (fun p => if p.2.der c.val = .empty then none
            else some (p.1, p.2.der c.val)) a) with
        | none =>
          simp only
          by_cases hn : r.nullable = true
          · simp only [hn, ite_true, Option.map_some]
            cases Alive.accept a <;> simp
          · simp [hn]
        | some q =>
          obtain ⟨k', n'⟩ := q
          by_cases hn : r.nullable = true
          · simp [hn]
          · simp [hn]
      | some n =>
        simp only [Option.map_some, better]
        cases hp : pick w (List.filterMap (fun p => if p.2.der c.val = .empty then none
            else some (p.1, p.2.der c.val)) a) with
        | none =>
          simp only
          cases Alive.accept a <;> simp
        | some q =>
          obtain ⟨k', n'⟩ := q
          simp only
          by_cases hlt : n < n'
          · simp [hlt]
          · simp [hlt]

theorem pick_nil (a : Alive) : pick [] a = a.accept.map (·, 0) := by
  induction a with
  | nil => rfl
  | cons p a ih =>
    obtain ⟨k, r⟩ := p
    simp only [pick, Re.longest, Alive.accept, ih]
    by_cases hn : r.nullable = true
    · simp only [hn, ite_true, Option.map_some]
      cases Alive.accept a <;> simp [better]
    · simp [hn, better]

theorem scan_eq_pick (a : Alive) (best : Option (Nat × Nat)) (n : Nat) (w : List U8) :
    scan a best n w = ((pick w a).map fun p => (p.1, n + p.2)).or best := by
  induction w generalizing a best n with
  | nil =>
    simp only [scan, pick_nil]
    cases a.accept <;> simp
  | cons c w ih =>
    simp only [scan, ih, pick_cons]
    cases pick w (a.next c.val) with
    | none => simp only [Option.map_none, Option.none_or]; cases a.accept <;> simp
    | some p => simp [Nat.add_assoc, Nat.add_comm 1]

theorem chooseFrom_eq_pick (w : List U8) (rules : List Re) (k : Nat) :
    chooseFrom w k rules = pick w ((rules.zipIdx k).map fun p => (p.2, p.1)) := by
  induction rules generalizing k with
  | nil => rfl
  | cons r rules ih => simp [chooseFrom, pick, ih]

/-- Running the rules one by one, or all at once, is the same. -/
theorem choose_eq_scan (rules : List Re) (w : List U8) :
    choose rules w = scan (.init rules) none 0 w := by
  simp [choose, chooseFrom_eq_pick, scan_eq_pick, Alive.init]

theorem better_mem {a b : Option (Nat × Nat)} {p : Nat × Nat} (h : better a b = some p) :
    a = some p ∨ b = some p := by
  unfold better at h; split at h
  · exact .inr h
  · exact .inl h
  · split at h
    · exact .inr h
    · exact .inl h

/-- A match is no longer than the input. -/
theorem pick_le {a : Alive} {w : List U8} {k n : Nat} (h : pick w a = some (k, n)) :
    n ≤ w.length := by
  induction a with
  | nil => simp [pick] at h
  | cons p a ih =>
    rcases better_mem h with h | h
    · simp only [Option.map_eq_some_iff, Prod.mk.injEq] at h
      obtain ⟨m, hm, -, rfl⟩ := h
      exact ((Re.longest_eq_some).1 hm).1
    · exact ih h

theorem choose_le {rules : List Re} {w : List U8} {k n : Nat} (h : choose rules w = some (k, n)) :
    n ≤ w.length := by
  rw [choose, chooseFrom_eq_pick] at h; exact pick_le h

/-! ### Reading on -/

@[simp] theorem scan_nil_alive (best : Option (Nat × Nat)) (n : Nat) (w : List U8) :
    scan [] best n w = best := by
  induction w generalizing n with
  | nil => simp [scan, Alive.accept]
  | cons c w ih => simpa [scan, Alive.accept, Alive.next] using ih (n + 1)

/-- Does the class `r` have `c`? -/
def Re.has (r : Re) (c : U8) : Bool :=
  match r with
  | .cls neg ranges => inCls neg ranges c.val
  | _ => false

/-- How many of the first bytes have the property `p`. -/
def span (p : U8 → Bool) (w : List U8) : Nat := (w.takeWhile p).length

@[simp] theorem span_nil (p : U8 → Bool) : span p [] = 0 := rfl

theorem span_cons (p : U8 → Bool) (c : U8) (w : List U8) :
    span p (c :: w) = if p c then span p w + 1 else 0 := by
  unfold span; by_cases h : p c = true <;> simp [h]

theorem span_le (p : U8 → Bool) (w : List U8) : span p w ≤ w.length := by
  induction w with
  | nil => simp
  | cons c w ih => rw [span_cons]; split <;> simp; omega

/-- A loop: while bytes have the property `p`, the rules that are alive stay the
same, and one of them, `k`, matches; the first byte without it ends them all. -/
theorem scan_loop {a : Alive} {k : Nat} (p : U8 → Bool) (hk : a.accept = some k)
    (hin : ∀ c, p c = true → a.next c.val = a) (hout : ∀ c, p c = false → a.next c.val = [])
    (best : Option (Nat × Nat)) (n : Nat) (w : List U8) :
    scan a best n w = some (k, n + span p w) := by
  induction w generalizing best n with
  | nil => simp [scan, hk]
  | cons c w ih =>
    rw [scan, span_cons]
    by_cases h : p c = true
    · rw [hin c h, ih]; simp [h, Nat.add_assoc, Nat.add_comm 1]
    · have h : p c = false := by simpa using h
      simp [hout c h, h, hk]

/-- A loop that goes on into other states: what a rule matched before does not
matter once `a` matches. -/
theorem scan_while {a : Alive} {k : Nat} (p : U8 → Bool) (hk : a.accept = some k)
    (hin : ∀ c, p c = true → a.next c.val = a)
    (best best' : Option (Nat × Nat)) (n : Nat) (w : List U8) :
    scan a best n w = scan a best' (n + span p w) (w.drop (span p w)) := by
  induction w generalizing best best' n with
  | nil => simp [scan, hk]
  | cons c w ih =>
    rw [span_cons]
    by_cases h : p c = true
    · simp only [h, ite_true, List.drop_succ_cons]
      rw [scan, hin c h, ih _ best']
      congr 1; omega
    · simp [h, scan, hk]

/-- A loop in a state where no rule matches. -/
theorem scan_while_none {a : Alive} (p : U8 → Bool) (hk : a.accept = none)
    (hin : ∀ c, p c = true → a.next c.val = a)
    (best : Option (Nat × Nat)) (n : Nat) (w : List U8) :
    scan a best n w = scan a best (n + span p w) (w.drop (span p w)) := by
  induction w generalizing n with
  | nil => simp
  | cons c w ih =>
    rw [span_cons]
    by_cases h : p c = true
    · simp only [h, ite_true, List.drop_succ_cons]
      rw [scan, hin c h, hk, Option.map_none, Option.none_or, ih]
      congr 1; omega
    · simp [h]

/-- Do the states `S` make a loop on the bytes with the property `p`? Each of
those bytes leads from one state of `S` to another, every other byte ends all
the rules, and rule `k` is the one that matches in each state. -/
def loops (S : List Alive) (p : U8 → Bool) (k : Nat) : Bool :=
  S.all fun a => a.accept == some k && (List.range 256).all fun n =>
    if p ⟨BitVec.ofNat 8 n⟩ then S.contains (a.next n) else (a.next n).isEmpty

theorem scan_of_loops {S : List Alive} {p : U8 → Bool} {k : Nat} (h : loops S p k = true)
    {a : Alive} (ha : a ∈ S) (best : Option (Nat × Nat)) (n : Nat) (w : List U8) :
    scan a best n w = some (k, n + span p w) := by
  induction w generalizing a best n with
  | nil =>
    simp only [loops, List.all_eq_true, Bool.and_eq_true, beq_iff_eq] at h
    simp [scan, (h a ha).1]
  | cons c w ih =>
    have h' := h
    simp only [loops, List.all_eq_true, Bool.and_eq_true, beq_iff_eq] at h'
    obtain ⟨hk, hn⟩ := h' a ha
    have hc := hn c.val (by simp [List.mem_range]; scalar_tac)
    have e : (⟨BitVec.ofNat 8 c.val⟩ : U8) = c := by
      obtain ⟨c⟩ := c; congr 1; apply BitVec.eq_of_toNat_eq; simp [UScalar.val]
    rw [e] at hc
    rw [scan, span_cons]
    by_cases hp : p c = true
    · simp only [hp, ite_true, List.contains_iff_mem] at hc
      rw [ih hc]; simp [hp, Nat.add_assoc, Nat.add_comm 1]
    · simp only [hp, Bool.false_eq_true, ite_false, List.isEmpty_iff] at hc
      simp [hc, hp, hk]

/-- After the bytes that have the property comes one that has not, or the end. -/
theorem drop_span (p : U8 → Bool) (w : List U8) :
    w.drop (span p w) = [] ∨ ∃ c w', w.drop (span p w) = c :: w' ∧ p c = false := by
  induction w with
  | nil => simp
  | cons c w ih =>
    rw [span_cons]
    by_cases h : p c = true
    · simpa [h] using ih
    · right; exact ⟨c, w, by simp [h], by simpa using h⟩

end Flex
