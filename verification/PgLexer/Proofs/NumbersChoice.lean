/-
Numbers, the automaton's side: a small table (`Q`) that says what flex does
after each part of a number, which the kernel checks against scan.l's rules.
-/
import PgLexer.Proofs.Machine
open Aeneas Aeneas.Std Result pg_lexer Flex

namespace Flex

/-- The alternatives at the top of a pattern. -/
def Re.alts : Re → List Re
  | .alt a b => a.alts ++ b.alts
  | r => [r]

/-- The same pattern, each alternative once. -/
def Re.norm (r : Re) : Re :=
  match r.alts.eraseDups with
  | [] => .empty
  | a :: l => l.foldl .alt a

theorem Re.matches_alts {r : Re} {w : List U8} : r.Matches w ↔ ∃ a ∈ r.alts, a.Matches w := by
  induction r with
  | alt a b iha ihb => simp [alts, iha, ihb, or_and_right, exists_or]
  | _ => simp [alts]

theorem Re.matches_foldl_alt {l : List Re} {a : Re} {w : List U8} :
    (l.foldl .alt a).Matches w ↔ a.Matches w ∨ ∃ b ∈ l, b.Matches w := by
  induction l generalizing a with
  | nil => simp
  | cons b l ih => simp [ih, or_assoc]

theorem Re.matches_norm {r : Re} {w : List U8} : r.norm.Matches w ↔ r.Matches w := by
  rw [matches_alts (r := r)]
  have h : ∀ a, a ∈ r.alts ↔ a ∈ r.alts.eraseDups := fun a => by simp
  simp only [h]
  unfold norm
  split
  · next h => simp [h]
  · next a l h => simp [h, matches_foldl_alt]

theorem Re.longest_congr {r r' : Re} (h : ∀ w, r.Matches w ↔ r'.Matches w) (w : List U8) :
    r.longest w = r'.longest w := by
  cases h1 : r'.longest w with
  | none =>
    rw [Re.longest_eq_none] at h1 ⊢
    exact fun m hm => by rw [h]; exact h1 m hm
  | some n =>
    rw [Re.longest_eq_some] at h1 ⊢
    exact ⟨h1.1, (h _).2 h1.2.1, fun m h2 h3 => by rw [h]; exact h1.2.2 m h2 h3⟩

/-- The rules `a`, each with its alternatives once. Without this the states
of the automaton would grow with the input. -/
def Alive.norm (a : Alive) : Alive := a.map fun p => (p.1, p.2.norm)

theorem pick_norm (w : List U8) (a : Alive) : pick w a.norm = pick w a := by
  induction a with
  | nil => rfl
  | cons p a ih =>
    simp only [Alive.norm, List.map_cons, pick] at ih ⊢
    rw [ih, Re.longest_congr (fun w => Re.matches_norm)]

theorem scan_norm (a : Alive) (best : Option (Nat × Nat)) (n : Nat) (w : List U8) :
    scan a.norm best n w = scan a best n w := by
  rw [scan_eq_pick, scan_eq_pick, pick_norm]

end Flex

namespace ScanL.Numbers

/-- Where a run of decimal digits stands in a number. -/
inductive Part
  /-- `12` -/
  | int
  /-- `.5`, `1.5` -/
  | frac
  /-- `1e5` -/
  | expInt
  /-- `1.5e5` -/
  | expFrac
  /-- `1e+5` -/
  | expSign
  deriving DecidableEq

/-- The rule for a number that ends with these digits: {decinteger},
{numeric} or {real}. -/
def Part.rule : Part → Nat
  | .int => 25
  | .frac => 32
  | _ => 34

/-- The first rule for trailing junk after them: {integer_junk},
{numeric_junk} or {real_junk}. -/
def Part.junk : Part → Nat
  | .int | .expInt => 36
  | .frac | .expFrac => 37
  | .expSign => 38

/-- The base of `0x1`, `0o1` or `0b1`. -/
inductive Radix
  | hex | oct | bin
  deriving DecidableEq

def Radix.digit : Radix → U8 → Bool
  | .hex => hexdigit.has
  | .oct => octdigit.has
  | .bin => bindigit.has

/-- {hexinteger}, {octinteger} or {bininteger} -/
def Radix.rule : Radix → Nat
  | .hex => 26
  | .oct => 27
  | .bin => 28

/-- {hexfail}, {octfail} or {binfail} -/
def Radix.fail : Radix → Nat
  | .hex => 29
  | .oct => 30
  | .bin => 31

/-- Where flex's automaton stands in a number. -/
inductive Q
  /-- After the first digit, which may be a zero. -/
  | first (zero : Bool)
  /-- After a digit; `sep`: a `_` came before it. -/
  | digits (p : Part) (sep : Bool)
  /-- After a `_` that a digit may follow. -/
  | under (p : Part)
  /-- In an identifier after the number. -/
  | junk (p : Part)
  /-- After `1.` -/
  | dot
  /-- After `1..` -/
  | dots
  /-- After `1e`, or `1.5e` -/
  | exp (frac : Bool)
  /-- After `1e+` -/
  | sign
  /-- After `0x` -/
  | radix (r : Radix)
  /-- After `0x_` -/
  | radixUnder (r : Radix)
  /-- After `0x1` -/
  | radixDigits (r : Radix)
  /-- After `0x1_` -/
  | radixDigitsUnder (r : Radix)
  deriving DecidableEq

/-- The rule that matches there. -/
def Q.rule : Q → Nat
  | .first _ => 25
  | .digits p _ => p.rule
  | .under p => p.junk
  | .junk p => p.junk
  | .dot => 32
  | .dots => 33
  | .exp frac => if frac then 37 else 36
  | .sign => 35
  | .radix r => r.fail
  | .radixUnder r => r.fail
  | .radixDigits r => r.rule
  | .radixDigitsUnder _ => 36

/-- The junk that a `$` starts: after a `_` it is part of the identifier that
the `_` starts, and so it is after an `e`. -/
def Part.dollar : Part → Bool → Option Q
  | p, true => some (.junk p)
  | .expInt, false => some (.junk .int)
  | .expFrac, false => some (.junk .frac)
  | _, false => none

/-- One more byte. -/
def Q.next (c : U8) : Q → Option Q
  | .first zero =>
    if zero && (c == 120#u8 || c == 88#u8) then some (.radix .hex)
    else if zero && (c == 111#u8 || c == 79#u8) then some (.radix .oct)
    else if zero && (c == 98#u8 || c == 66#u8) then some (.radix .bin)
    else digits .int false
  | .digits p sep => digits p sep
  | .under p =>
    if decdigit.has c then some (.digits p true)
    else if ident_cont.has c then some (.junk p) else none
  | .junk p => if ident_cont.has c then some (.junk p) else none
  | .dot =>
    if decdigit.has c then some (.digits .frac false)
    else if c == 46#u8 then some .dots
    else if c == 101#u8 || c == 69#u8 then some (.exp true)
    else if ident_start.has c then some (.junk .frac) else none
  | .dots => none
  | .exp frac =>
    if decdigit.has c then some (.digits (if frac then .expFrac else .expInt) false)
    else if c == 43#u8 || c == 45#u8 then some .sign
    else if ident_cont.has c then some (.junk (if frac then .frac else .int)) else none
  | .sign => if decdigit.has c then some (.digits .expSign false) else none
  | .radix r =>
    if r.digit c then some (.radixDigits r)
    else if c == 95#u8 then some (.radixUnder r)
    else if ident_cont.has c then some (.junk .int) else none
  | .radixUnder r =>
    if r.digit c then some (.radixDigits r)
    else if ident_cont.has c then some (.junk .int) else none
  | .radixDigits r =>
    if r.digit c then some (.radixDigits r)
    else if c == 95#u8 then some (.radixDigitsUnder r)
    else if ident_cont.has c then some (.junk .int) else none
  | .radixDigitsUnder r =>
    if r.digit c then some (.radixDigits r)
    else if ident_cont.has c then some (.junk .int) else none
where
  digits (p : Part) (sep : Bool) : Option Q :=
    if decdigit.has c then some (.digits p sep)
    else if c == 95#u8 then some (.under p)
    else if p == .int && c == 46#u8 then some .dot
    else if (p == .int || p == .frac) && (c == 101#u8 || c == 69#u8) then
      some (.exp (p == .frac))
    else if ident_start.has c then some (.junk p)
    else if c == 36#u8 then p.dollar sep
    else none

/-! ### Flex's states -/

def Part.text : Part → List Nat
  | .int => [48]
  | .frac => [46, 48]
  | .expInt => [48, 101, 48]
  | .expFrac => [46, 48, 101, 48]
  | .expSign => [48, 101, 43, 48]

def Radix.letter : Radix → Nat
  | .hex => 120
  | .oct => 111
  | .bin => 98

/-- Text that leads there. -/
def Q.text : Q → List Nat
  | .first zero => if zero then [48] else [49]
  | .digits p sep => p.text ++ if sep then [95, 48] else [48]
  | .under p => p.text ++ [95]
  | .junk p => p.text ++ [97]
  | .dot => [48, 46]
  | .dots => [48, 46, 46]
  | .exp frac => if frac then [46, 48, 101] else [48, 101]
  | .sign => [48, 101, 43]
  | .radix r => [48, r.letter]
  | .radixUnder r => [48, r.letter, 95]
  | .radixDigits r => [48, r.letter, 48]
  | .radixDigitsUnder r => [48, r.letter, 48, 95]

/-- The rules that are alive there, as `Alive.norm` leaves them. -/
def Q.alive (q : Q) : Alive :=
  q.text.foldl (fun a c => (a.next c).norm) (Start.initial.after []).norm

def Part.all : List Part := [.int, .frac, .expInt, .expFrac, .expSign]
def Radix.all : List Radix := [.hex, .oct, .bin]

def Q.all : List Q :=
  [.first true, .first false, .dot, .dots, .exp true, .exp false, .sign] ++
  Part.all.flatMap (fun p => [.digits p false, .digits p true, .under p, .junk p]) ++
  Radix.all.flatMap fun r => [.radix r, .radixUnder r, .radixDigits r, .radixDigitsUnder r]

theorem Q.mem_all (q : Q) : q ∈ Q.all := by
  cases q with
  | first z => cases z <;> decide
  | digits p s => cases p <;> cases s <;> decide
  | under p => cases p <;> decide
  | junk p => cases p <;> decide
  | dot => decide
  | dots => decide
  | exp f => cases f <;> decide
  | sign => decide
  | radix r => cases r <;> decide
  | radixUnder r => cases r <;> decide
  | radixDigits r => cases r <;> decide
  | radixDigitsUnder r => cases r <;> decide


end ScanL.Numbers

namespace Flex

/-- The classes of bytes in a pattern. -/
def Re.classes : Re → List Re
  | .cls neg ranges => [.cls neg ranges]
  | .seq a b => a.classes ++ b.classes
  | .alt a b => a.classes ++ b.classes
  | .star a => a.classes
  | _ => []

/-- Bytes that every class of a pattern treats alike lead to the same state. -/
theorem Re.der_congr {c c' : U8} {r : Re} (h : ∀ k ∈ r.classes, k.has c = k.has c') :
    r.der c.val = r.der c'.val := by
  induction r with
  | cls neg ranges =>
    have := h (.cls neg ranges) (by simp [classes])
    simp only [has] at this
    simp [der, this]
  | seq a b iha ihb =>
    simp only [classes, List.mem_append] at h
    simp only [der, iha (fun k hk => h k (.inl hk)), ihb (fun k hk => h k (.inr hk))]
  | alt a b iha ihb =>
    simp only [classes, List.mem_append] at h
    simp only [der, iha (fun k hk => h k (.inl hk)), ihb (fun k hk => h k (.inr hk))]
  | star a iha => simp only [der, iha h]
  | _ => rfl

theorem Alive.next_congr {c c' : U8} {a : Alive}
    (h : ∀ p ∈ a, ∀ k ∈ p.2.classes, k.has c = k.has c') : a.next c.val = a.next c'.val := by
  induction a with
  | nil => rfl
  | cons p a ih =>
    simp only [List.mem_cons, forall_eq_or_imp] at h
    have ih := ih h.2
    simp only [Alive.next, List.filterMap_cons] at ih ⊢
    rw [ih, Re.der_congr h.1]

end Flex

namespace ScanL.Numbers

/-- The classes of bytes in the rules for numbers. -/
def numberClasses : List Re :=
  [decdigit, hexdigit, octdigit, bindigit, ident_start, ident_cont, .cls false [(95, 95)],
   .cls false [(46, 46)], .cls false [(69, 69), (101, 101)], .cls false [(45, 45), (43, 43)],
   .cls false [(120, 120), (88, 88)], .cls false [(111, 111), (79, 79)],
   .cls false [(98, 98), (66, 66)]]

/-- A byte that every class of the rules for numbers treats as it treats `c`. -/
def likeByte (c : U8) : U8 :=
  if bindigit.has c then 48#u8
  else if octdigit.has c then 50#u8
  else if decdigit.has c then 56#u8
  else if c == 101#u8 || c == 69#u8 then 101#u8
  else if c == 98#u8 || c == 66#u8 then 98#u8
  else if hexdigit.has c then 97#u8
  else if c == 120#u8 || c == 88#u8 then 120#u8
  else if c == 111#u8 || c == 79#u8 then 111#u8
  else if c == 95#u8 then 95#u8
  else if ident_start.has c then 103#u8
  else if c == 36#u8 then 36#u8
  else if c == 46#u8 then 46#u8
  else if c == 43#u8 || c == 45#u8 then 43#u8
  else 32#u8

def likeBytes : List U8 :=
  [48#u8, 50#u8, 56#u8, 101#u8, 98#u8, 97#u8, 120#u8, 111#u8, 95#u8, 103#u8, 36#u8, 46#u8, 43#u8, 32#u8]

theorem likeByte_classes (c : U8) :
    (numberClasses.all fun k => k.has (likeByte c) == k.has c) = true := by
  revert c; each_byte

theorem likeByte_mem (c : U8) : likeBytes.contains (likeByte c) = true := by
  revert c; each_byte

/-- What `Q.next` asks of a byte. -/
theorem likeByte_tests (c : U8) :
    ((likeByte c == 120#u8 || likeByte c == 88#u8) = (c == 120#u8 || c == 88#u8) ∧
     (likeByte c == 111#u8 || likeByte c == 79#u8) = (c == 111#u8 || c == 79#u8) ∧
     (likeByte c == 98#u8 || likeByte c == 66#u8) = (c == 98#u8 || c == 66#u8) ∧
     (likeByte c == 101#u8 || likeByte c == 69#u8) = (c == 101#u8 || c == 69#u8) ∧
     (likeByte c == 43#u8 || likeByte c == 45#u8) = (c == 43#u8 || c == 45#u8) ∧
     (likeByte c == 95#u8) = (c == 95#u8) ∧ (likeByte c == 46#u8) = (c == 46#u8) ∧
     (likeByte c == 36#u8) = (c == 36#u8)) := by
  revert c; each_byte

/-- What the table claims of flex's automaton. -/
def Q.check (q : Q) : Bool :=
  q.alive.accept == some q.rule &&
  (q.alive.all fun p => p.2.classes.all numberClasses.contains) &&
  likeBytes.all fun c => (q.alive.next c.val).norm == ((q.next c).elim [] Q.alive)

theorem check_all : Q.all.all Q.check = true := by decide +kernel

/-- `Q.next` treats a byte as it treats `likeByte` of it. -/
theorem Q.next_likeByte (q : Q) (c : U8) : q.next (likeByte c) = q.next c := by
  have h := likeByte_classes c
  simp only [numberClasses, List.all_cons, List.all_nil, Bool.and_true, Bool.and_eq_true,
    beq_iff_eq] at h
  obtain ⟨h1, h2, h3, h4, h5, h6, -⟩ := h
  obtain ⟨t1, t2, t3, t4, t5, t6, t7, t8⟩ := likeByte_tests c
  have hr : ∀ r : Radix, r.digit (likeByte c) = r.digit c := by
    intro r; cases r <;> assumption
  cases q <;> simp only [Q.next, Q.next.digits, h1, h5, h6, hr, t1, t2, t3, t4, t5, t6, t7, t8]

/-- The table is what flex's automaton does. -/
theorem Q.alive_next (q : Q) (c : U8) :
    (q.alive.next c.val).norm = (q.next c).elim [] Q.alive := by
  have h := List.all_eq_true.1 check_all q q.mem_all
  simp only [Q.check, Bool.and_eq_true, List.all_eq_true, beq_iff_eq, List.contains_iff_mem] at h
  obtain ⟨⟨-, h1⟩, h2⟩ := h
  have hc := likeByte_classes c
  simp only [List.all_eq_true, beq_iff_eq] at hc
  rw [Alive.next_congr (c' := likeByte c) (fun p hp k hk => (hc k (h1 p hp k hk)).symm),
    h2 _ (by simpa using likeByte_mem c), q.next_likeByte]

theorem Q.accept_alive (q : Q) : q.alive.accept = some q.rule := by
  have h := List.all_eq_true.1 check_all q q.mem_all
  simp only [Q.check, Bool.and_eq_true, beq_iff_eq] at h
  exact h.1.1

/-! ### The automaton over the input -/

/-- The rule that wins from the state `q` at offset `i`, and where its match
ends. -/
def Q.run (q : Q) (i : Nat) : List U8 → Nat × Nat
  | [] => (q.rule, i)
  | c :: w =>
    match q.next c with
    | some q' => q'.run (i + 1) w
    | none => (q.rule, i)

theorem scan_alive (q : Q) (best : Option (Nat × Nat)) (n : Nat) (w : List U8) :
    scan q.alive best n w = some (q.run n w) := by
  induction w generalizing q best n with
  | nil => simp [scan, q.accept_alive, Q.run]
  | cons c w ih =>
    rw [scan, ← scan_norm, q.alive_next, q.accept_alive, Q.run]
    cases q.next c with
    | none => simp
    | some q' => simp [ih]

theorem Q.run_add (q : Q) (a n : Nat) (w : List U8) :
    q.run (a + n) w = ((q.run n w).1, a + (q.run n w).2) := by
  induction w generalizing q n with
  | nil => rfl
  | cons c w ih =>
    simp only [Q.run]
    cases q.next c with
    | none => rfl
    | some q' => exact ih q' (n + 1)

/-- `run` on what is left of the input at `i`. -/
def Q.at (q : Q) (src : List U8) (i : Nat) : Nat × Nat := q.run i (src.drop i)

theorem Q.next_zero (q : Q) : q.next 0#u8 = none := by
  have : (Q.all.all fun q => q.next 0#u8 == none) = true := by decide +kernel
  simpa using List.all_eq_true.1 this q q.mem_all

/-- A step. -/
theorem Q.at_eq (q : Q) (src : List U8) (i : Nat) :
    q.at src i = match q.next (byteAt src i) with
      | some q' => q'.at src (i + 1)
      | none => (q.rule, i) := by
  unfold Q.at
  by_cases h : i < src.length
  · rw [drop_eq_cons h, Q.run]
  · rw [List.drop_eq_nil_of_le (by omega), byteAt_of_le (by omega), q.next_zero]; rfl

/-- The first digit, and a `.` with a digit after it, lead into the table. -/
theorem first_digit :
    ((List.range 256).all fun n =>
      !decdigit.has ⟨BitVec.ofNat 8 n⟩ ||
        (((Start.initial.after []).norm.next n).norm == (Q.first (n == 48)).alive &&
         (((Start.initial.after []).norm.next 46).norm.next n).norm ==
           (Q.digits .frac false).alive)) = true := by
  decide +kernel

end ScanL.Numbers
