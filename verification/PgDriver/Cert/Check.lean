/-
Checks of a parser's tables that Lean's kernel runs.

yacc.c trusts its tables: it pops as many states as a rule's right-hand side has symbols, looks
the next state up, and goes on reducing for as long as the tables say so. That this is right
is a property of the tables of gram.y, not of the code. This file has the checks of it,
Cert/Pg18.lean runs them, and Cert/Sound.lean says what follows.

**What a state says about the stack.** For each state `s` there is a set of facts that hold
whenever `s` is on top of the stack. A fact is about the state `j` places below the top, for
some `j`: that it has a transition on a nonterminal `A`, or that it was entered on a symbol `X`.
The facts about `j = 0` are what `s` itself is like. A reduction by a rule `A: X₁ ... Xₙ` needs
the facts that the states of the right-hand side were entered on `Xₙ` to `X₁`, and that the
state below them has a transition on `A`. So the checks are:

* the facts of `s` have what each reduction in `s` needs;
* when a transition leads from `s` to `t`, the facts of `t` about the places below `t` are facts of
  `s`, one place higher;
* a transition on `X` leads to a state whose own facts say that it was entered on `X`.

**Why reductions end.** Every stack has a potential, and each reduction lowers it. The potential is
the sum of a weight for each symbol on the stack and of a number for the state on top.
A symbol that derives the empty string has a weight that depends on the state below it, because a
state may reduce by `opt_x: %empty` and go to a state that does the same for the next symbol.

**The kernel's time.** A set of facts is one number, and a fact one of its bits, so that the kernel
compares two sets with one operation on big numbers. What takes time is each step of a
recursor, and each argument that is computed again, because the kernel passes arguments without
computing them. Hence the shape of the definitions: they are small, they use recursors
(`sel`) and the functions on `Nat` that the kernel has code for, and `force` computes an argument
first, so that the kernel finds in its cache what it has done for the same one before.
-/
namespace Cert

/-! ### Programs for the kernel -/

/-- `if c then a else b` -/
noncomputable def sel {α : Type} (c : Bool) (a b : α) : α :=
  Bool.rec (motive := fun _ => α) b a c

/-- `p x`, with `x` computed first. -/
noncomputable def force (x : Nat) (p : Nat → Bool) : Bool :=
  Nat.rec (motive := fun _ => Bool) (p 0) (fun n _ => p (Nat.succ n)) x

/-- A table: the value at an index, found by halving. -/
inductive Tree (α : Type)
  | leaf (v : α)
  | node (m : Nat) (l r : Tree α)

noncomputable def Tree.get {α : Type} (t : Tree α) : Nat → α :=
  Tree.rec (motive := fun _ => Nat → α) (fun v _ => v)
    (fun m _ _ l r i => sel (Nat.ble m i) (r i) (l i)) t

/-- Digit `i` of `x` in base `2 ^ w`. -/
def digit (w x i : Nat) : Nat := Nat.mod (Nat.shiftRight x (Nat.mul w i)) (Nat.pow 2 w)

/-- `p i a b` for the first `n` digits `a` of `x` and `b` of `y`, in base `2 ^ w`, where `i` counts
on from an index. -/
noncomputable def scan (w : Nat) (p : Nat → Nat → Nat → Bool) (n : Nat) : Nat → Nat → Nat → Bool :=
  Nat.rec (motive := fun _ => Nat → Nat → Nat → Bool) (fun _ _ _ => true)
    (fun _ ih i x y =>
      sel (p i (Nat.mod x (Nat.pow 2 w)) (Nat.mod y (Nat.pow 2 w)))
        (ih (Nat.succ i) (Nat.shiftRight x w) (Nat.shiftRight y w)) false) n

/-- The same for `2 ^ k` digits, by halving: `x` in base `2 ^ v` and `y` in base `2 ^ w`. -/
noncomputable def halves (v w : Nat) (p : Nat → Nat → Nat → Bool) (k : Nat) :
    Nat → Nat → Nat → Bool :=
  Nat.rec (motive := fun _ => Nat → Nat → Nat → Bool)
    (fun i x y => p i (Nat.mod x (Nat.pow 2 v)) (Nat.mod y (Nat.pow 2 w)))
    (fun k ih i x y =>
      sel (ih i (Nat.mod x (Nat.pow 2 (Nat.mul v (Nat.pow 2 k))))
          (Nat.mod y (Nat.pow 2 (Nat.mul w (Nat.pow 2 k)))))
        (ih (Nat.add i (Nat.pow 2 k)) (Nat.shiftRight x (Nat.mul v (Nat.pow 2 k)))
          (Nat.shiftRight y (Nat.mul w (Nat.pow 2 k)))) false) k

/-- `a ⊆ b`, for sets of bits. -/
def subset (a b : Nat) : Bool := Nat.beq (Nat.land a b) a

/-! ### The certificate -/

/-- What the checks need besides the tables. An entry of a signed table is its number less the
table's bias, `2 ^ 15` or `2 ^ 31`. -/
structure Data where
  /-- YYNTOKENS -/
  nt : Nat
  /-- YYNNTS -/
  nn : Nat
  /-- YYNSTATES -/
  ns : Nat
  /-- YYNRULES -/
  nr : Nat
  /-- YYLAST -/
  last : Nat
  /-- YYFINAL -/
  final : Nat
  /-- YYPACT_NINF and YYTABLE_NINF, with the biases of their tables -/
  pactNinf : Nat
  tableNinf : Nat
  yypgoto : Nat
  yydefgoto : Nat
  /-- `yycheck` and `yytable`, 64 entries of the one and then of the other in a number. -/
  entries : Tree Nat
  /-- The facts that hold when a state is on top. -/
  facts : Tree Nat
  /-- The nonterminals on which a state's facts say that it has a transition, 10 bits each. Number 0
  is `$accept`: nothing goes on it, and that fact only says that a state is state 0. -/
  gotos : Tree Nat
  /-- The facts that the entries of a row of `yytable` need, with the row's `yypact`. States
  can share a row. -/
  rows : Tree (Nat × Nat)
  /-- The facts that the reduction by a rule needs. -/
  needs : Tree Nat
  /-- The rules: the left-hand side, and the right-hand side from right to left. -/
  rules : Tree (Nat × List Nat)
  /-- The weight of a symbol, 32 bits each: less than `R` for one that derives the empty
  string, and then it is a factor of the number of the state below. -/
  weights : Nat
  /-- The number of a state, 32 bits each. -/
  bound : Nat
  R : Nat
  M : Nat

namespace Data
variable (d : Data)

/-- How many bits a place of the stack has: one for each nonterminal, and 22 for the symbol. -/
def width : Nat := Nat.add d.nn 22

/-- The 11 bits of a symbol, and then their complement: no set has the bits of two symbols without
having the bits of none. -/
def code (X : Nat) : Nat := Nat.add X (Nat.mul 2048 (Nat.sub 2047 X))

/-- The fact that a state was entered on `X`. -/
def entered (X : Nat) : Nat := Nat.shiftLeft (code X) d.nn

noncomputable def own (s : Nat) : Nat := d.facts.get s

/-- What the facts of `s` say of the places below it. -/
noncomputable def below (s : Nat) : Nat := Nat.shiftRight (d.own s) d.width

/-- The bits of the symbol on which `s` is entered. -/
noncomputable def symbolBits (s : Nat) : Nat := Nat.mod (Nat.shiftRight (d.own s) d.nn) 4194304

/-- The symbol on which `s` is entered. -/
noncomputable def symbol (s : Nat) : Nat := Nat.mod (d.symbolBits s) 2048

noncomputable def rowKey (b : Nat) : Nat := (d.rows.get b).1
noncomputable def rowFacts (b : Nat) : Nat := (d.rows.get b).2

/-! ### Entries of `yytable` -/

/-- A reduction by `r` in states that all have the facts `facts`. Rule 1 is Bison's own,
`$accept: parse_toplevel $end`, by which nothing reduces. -/
noncomputable def reduceOk (facts r : Nat) : Bool :=
  sel (Nat.ble 2 r) (sel (Nat.ble r d.nr) (subset (d.needs.get r) facts) false) false

/-- A shift of the token `X` to the state `t`. 0 is the end of the input, which is shifted only to
accept; 1 is `error`, and 2 a token that the grammar does not have. -/
noncomputable def tokenOk (X t : Nat) : Bool :=
  sel (Nat.ble 1 t) (sel (Nat.ble (Nat.succ t) d.ns) (sel (Nat.beq (d.symbol t) X)
    (sel (Nat.ble 3 X) true (sel (Nat.beq X 0) (Nat.beq t d.final) false)) false) false) false

/-- The same in the states of row `b`. -/
noncomputable def shiftOk (b X t : Nat) : Bool :=
  sel (subset (d.below t) (d.rowFacts b)) (d.tokenOk X t) false

/-- The entry `x` for the token `X` in row `b`. -/
noncomputable def actionOk (X x b : Nat) : Bool :=
  sel (Nat.ble x 32768)
    (sel (Nat.beq x d.tableNinf) true (force (Nat.sub 32768 x) (d.reduceOk (d.rowFacts b))))
    (force (Nat.sub x 32768) (d.shiftOk b X))

/-- The same if there is a row `b`. -/
noncomputable def cellOk (X x b : Nat) : Bool :=
  sel (Nat.beq (d.rowKey b) b) (d.actionOk X x b) true

/-- Entry `i` of `yytable` is `x`, and `yycheck` says `X`. -/
noncomputable def symbolCellOk (i x X : Nat) : Bool :=
  sel (Nat.ble (Nat.succ X) d.nt) (force (Nat.sub (Nat.add i 2147483648) X) (d.cellOk X x)) true

/-- The same with the number `c` of `yycheck`. What is less than 0 there becomes too large for a
token. -/
noncomputable def entryOk (i c x : Nat) : Bool :=
  force (Nat.mod (Nat.add c 32768) 65536) (d.symbolCellOk i x)

/-- The 64 entries from `64 * j` on: `cs` and `xs` are what the two tables have. -/
noncomputable def entriesOk (j cs xs : Nat) : Bool :=
  sel (Nat.ble j (Nat.div d.last 64))
    (sel (Nat.beq (d.entries.get j) (Nat.lor cs (Nat.shiftLeft xs 1024)))
      (scan 16 d.entryOk 64 (Nat.mul 64 j) cs xs) false) true

/-! ### States -/

/-- Entry `i` of `yycheck`, and of `yytable`. -/
noncomputable def check (i : Nat) : Nat := digit 16 (d.entries.get (Nat.div i 64)) (Nat.mod i 64)
noncomputable def table (i : Nat) : Nat :=
  digit 16 (d.entries.get (Nat.div i 64)) (Nat.add 64 (Nat.mod i 64))

/-- `Yacc.goto`: the state to go to from `s` on the nonterminal `A`. `i` is `yypgoto[A] + s`, or too
large if that is less than 0. -/
noncomputable def goto₂ (s A i : Nat) : Nat :=
  sel (Nat.beq (d.check i) (Nat.add 32768 s)) (Nat.sub (d.table i) 32768) (digit 16 d.yydefgoto A)
noncomputable def goto₁ (s A i : Nat) : Nat :=
  sel (Nat.ble i d.last) (d.goto₂ s A i) (digit 16 d.yydefgoto A)
noncomputable def goto (s A : Nat) : Nat :=
  d.goto₁ s A (Nat.mod (Nat.add (Nat.add (digit 16 d.yypgoto A) s) 1015808) 1048576)

/-- The weight of a symbol, and the number of a state. -/
def weight (X : Nat) : Nat := digit 32 d.weights X
def bnd (s : Nat) : Nat := digit 32 d.bound s

/-- When `X` derives the empty string, the number of `t` is much less than that of `s`. -/
noncomputable def boundOk (s X t : Nat) : Bool :=
  sel (Nat.ble d.R (d.weight X)) true (Nat.ble (Nat.succ (Nat.mul d.R (d.bnd t))) (d.bnd s))

/-- The transition from `s` on the nonterminal `X` leads to `t`. -/
noncomputable def edgeOk (s X t : Nat) : Bool :=
  sel (Nat.ble 1 t) (sel (Nat.ble (Nat.succ t) d.ns) (sel (Nat.beq (d.symbol t) X)
    (sel (subset (d.below t) (d.own s)) (d.boundOk s X t) false) false) false) false

noncomputable def gotoOk (s A : Nat) : Bool := force (d.goto s A) (d.edgeOk s (Nat.add d.nt A))

/-- The check of the nonterminal `A`, the first digit of `g`, and then of the others. -/
noncomputable def gotosStep (s g m : Nat) (next : Nat → Nat → Bool) (A : Nat) : Bool :=
  sel (d.gotoOk s A) (next (Nat.shiftRight g 10) (Nat.xor m (Nat.pow 2 A))) false

/-- `gotoOk` for each digit of `g`, at most `n`. They are the bits of `m`. -/
noncomputable def gotosOk (s : Nat) (n : Nat) : Nat → Nat → Bool :=
  Nat.rec (motive := fun _ => Nat → Nat → Bool) (fun _ _ => false)
    (fun _ next g m => Nat.rec (motive := fun _ => Bool) (Nat.beq m 0)
      (fun g _ => force (Nat.mod (Nat.succ g) 1024) (d.gotosStep s (Nat.succ g) m next)) g) n

/-- State 0 is entered on nothing, and has nothing below. Every other state is entered on one
symbol, and does not have the fact of state 0. -/
noncomputable def symbolOk (s : Nat) : Bool :=
  sel (Nat.beq s 0) (Nat.beq (Nat.shiftRight (d.own s) d.nn) 0)
    (sel (Nat.beq (Nat.mod (d.own s) 2) 0) (Nat.beq (d.symbolBits s) (code (d.symbol s))) false)

/-- `b` is the state's `yypact`. A token added to it does not leave the type `int`. -/
noncomputable def rowOk (b s : Nat) : Bool :=
  sel (Nat.beq b d.pactNinf) true (sel (Nat.beq (d.rowKey b) b)
    (sel (subset (d.rowFacts b) (d.own s)) (Nat.ble b 4294901760) false) false)

/-- `r` is the state's `yydefact`: the rule to reduce by on a token without an entry. In the
final state the automaton has accepted. -/
noncomputable def defaultOk (r s : Nat) : Bool :=
  sel (Nat.beq s d.final) (subset (d.needs.get 1) (d.own s))
    (sel (Nat.beq r 0) true (d.reduceOk (d.own s) r))

noncomputable def stateOk₁ (b r s : Nat) : Bool :=
  sel (Nat.ble d.ns s) true (sel (d.symbolOk s) (sel (d.rowOk b s) (sel (d.defaultOk r s)
    (sel (Nat.ble (Nat.succ (Nat.mul d.R (d.bnd s))) d.M)
      (d.gotosOk s d.nn (d.gotos.get s) (Nat.land (d.own s) (Nat.sub (Nat.pow 2 d.nn) 2)))
      false) false) false) false)

noncomputable def stateOk (s b r : Nat) : Bool := force s (d.stateOk₁ b r)

/-! ### Rules -/

/-- The facts that the reduction by `lhs: rhs` needs, where `rhs` is from right to left and `lhs`
counts from the first nonterminal. -/
noncomputable def needsOf (lhs : Nat) (rhs : List Nat) : Nat :=
  List.rec (motive := fun _ => Nat) (Nat.pow 2 lhs)
    (fun X _ ih => Nat.lor (d.entered X) (Nat.shiftLeft ih d.width)) rhs

/-- The weights of the symbols that do not derive the empty string, together. -/
noncomputable def heavy (rhs : List Nat) : Nat :=
  List.rec (motive := fun _ => Nat) 0
    (fun X _ ih => sel (Nat.ble d.R (d.weight X)) (Nat.add (d.weight X) ih) ih) rhs

/-- The first symbol of the right-hand side, if there is one, has a greater weight than `w`. -/
noncomputable def firstOk (w : Nat) (rhs : List Nat) : Bool :=
  List.rec (motive := fun _ => Bool) true
    (fun X rest ih => List.rec (motive := fun _ => Bool) (Nat.ble (Nat.succ w) (d.weight X))
      (fun _ _ _ => ih) rest) rhs

/-- The reduction by the rule lowers the potential. -/
noncomputable def weightOk (lhs : Nat) (rhs : List Nat) : Bool :=
  sel (Nat.beq (d.heavy rhs) 0)
    (sel (Nat.ble (Nat.succ (d.weight lhs)) d.R) (d.firstOk (d.weight lhs) rhs) false)
    (sel (Nat.ble (Nat.succ (d.weight lhs)) d.R) (Nat.ble d.M (d.heavy rhs))
      (Nat.ble (Nat.add (d.weight lhs) d.M) (d.heavy rhs)))

/-- The symbols have 11 bits. -/
noncomputable def symbolsOk (rhs : List Nat) : Bool :=
  List.rec (motive := fun _ => Bool) true (fun X _ ih => sel (Nat.ble (Nat.succ X) 2048) ih false) rhs

/-- Rule `r` is `rule`, and the tables have `lhs` and `len` for it. -/
noncomputable def ruleOk₁ (r lhs len : Nat) (rule : Nat × List Nat) : Bool :=
  sel (symbolsOk rule.2) (sel (Nat.beq lhs rule.1) (sel (Nat.beq len rule.2.length)
    (sel (Nat.ble d.nt lhs) (sel (Nat.ble (Nat.succ lhs) (Nat.add d.nt d.nn))
      (sel (Nat.beq (d.needs.get r) (d.needsOf (Nat.sub lhs d.nt) rule.2))
        (sel (Nat.beq r 1) true (sel (Nat.ble (Nat.succ d.nt) lhs) (d.weightOk lhs rule.2) false))
        false) false) false) false) false) false

/-- Rule 0 does not exist. -/
noncomputable def ruleOk (r lhs len : Nat) : Bool :=
  sel (Nat.beq r 0) true (sel (Nat.ble r d.nr) (d.ruleOk₁ r lhs len (d.rules.get r)) true)

end Data
end Cert
