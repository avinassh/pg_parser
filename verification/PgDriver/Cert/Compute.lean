/-
How the certificate of Cert/Check.lean is found. Nothing here is trusted: the kernel checks
the numbers that come out, whatever they are.

`bison_certificate "tables.rs" "symbols.rs" "gram.y"` computes them when Lean compiles the
command, and defines `data`, the certificate, and `names`, the names of the symbols in Bison's
numbers.
-/
import PgDriver.Bison.Table
import PgDriver.Bison.Grammar
import PgDriver.Cert.Check
open Lean Elab Command Bison

namespace Cert.Compute

/-- The strings of `pub static YYTNAME: [&str; 1276] = [`. -/
def symbolNames (text : String) : Except String (Array String) := do
  let some body := (text.splitOn "pub static YYTNAME: ")[1]? | throw "no YYTNAME"
  let mut names := #[]
  for line in (body.splitOn "\n").drop 1 do
    if line = "];" then return names
    let line := line.trimAscii.toString
    unless line.startsWith "\"" ∧ line.endsWith "\"," do throw s!"not a name: '{line}'"
    let rec unescape : List Char → List Char
      | '\\' :: c :: rest => c :: unescape rest
      | c :: rest => c :: unescape rest
      | [] => []
    names := names.push (String.ofList (unescape ((line.drop 1).dropEnd 2).toString.toList))
  throw "YYTNAME does not end"

/-- The grammar and the tables, as arrays. -/
structure Input where
  nt : Nat
  nn : Nat
  ns : Nat
  nr : Nat
  last : Nat
  final : Nat
  pactNinf : Int
  tableNinf : Int
  yypact : Array Int
  yydefact : Array Int
  yypgoto : Array Int
  yydefgoto : Array Int
  yytable : Array Int
  yycheck : Array Int
  names : Array String
  /-- Rule 0 does not exist, and rule 1 is `$accept: parse_toplevel $end`. -/
  rules : Array (Nat × List Nat)

def Input.width (g : Input) : Nat := g.nn + 22

/-- As `Cert.Data.entered`. -/
def Input.entered (g : Input) (X : Nat) : Nat := (X + 2048 * (2047 - X)) <<< g.nn

def Input.goto (g : Input) (s A : Nat) : Nat :=
  let i := g.yypgoto[A]! + s
  if 0 ≤ i ∧ i ≤ g.last ∧ g.yycheck[i.toNat]! = s then g.yytable[i.toNat]!.toNat
  else g.yydefgoto[A]!.toNat

/-- As `Cert.Data.needsOf`. -/
def Input.needsOf (g : Input) (r : Nat) : Nat :=
  let (lhs, rhs) := g.rules[r]!
  rhs.reverse.foldr (fun X need => g.entered X ||| (need <<< g.width)) (2 ^ (lhs - g.nt))

/-- The sets of facts of `Cert.Data.facts` and `Cert.Data.rows`: the smallest that have what the
reductions need and are closed under the transitions. The third array says on which bits of a
state's set a transition was followed. -/
structure Facts where
  facts : Array Nat
  /-- The rows: `yypact`, and the facts. -/
  rows : Array (Int × Nat)
  /-- The transitions on nonterminals that something needs: from, symbol, to. -/
  gotos : Array (Nat × Nat × Nat)

def facts (g : Input) : Facts := Id.run do
  let w := g.width
  let mask := 2 ^ g.nn - 1
  -- The rows, the states of each, and the entries of each.
  let mut rowOf : Std.HashMap Int Nat := {}
  let mut rows : Array (Int × Nat) := #[]
  let mut states : Array (Array Nat) := #[]
  for s in [0:g.ns] do
    let b := g.yypact[s]!
    if b ≠ g.pactNinf then
      match rowOf[b]? with
      | some j => states := states.modify j (·.push s)
      | none =>
        rowOf := rowOf.insert b rows.size
        rows := rows.push (b, 0)
        states := states.push #[s]
  let needs := (Array.range (g.nr + 1)).map fun r => if r = 0 then 0 else g.needsOf r
  let mut facts : Array Nat := .replicate g.ns 0
  -- From which rows and from which states a state is entered.
  let mut fromRows : Array (Array Nat) := .replicate g.ns #[]
  let mut fromStates : Array (Array Nat) := .replicate g.ns #[]
  let mut followed : Array Nat := .replicate g.ns 0
  let mut gotos := #[]
  for i in [0:g.last + 1] do
    let X := g.yycheck[i]!
    if 0 ≤ X ∧ X < g.nt then
      if let some j := rowOf[(i : Int) - X]? then
        let a := g.yytable[i]!
        if 0 < a then
          fromRows := fromRows.modify a.toNat (·.push j)
          facts := facts.modify a.toNat (· ||| g.entered X.toNat)
        else if a ≠ g.tableNinf then
          rows := rows.modify j fun (b, f) => (b, f ||| needs[(-a).toNat]!)
  for s in [0:g.ns] do
    let r := if s = g.final then 1 else g.yydefact[s]!.toNat
    if r ≠ 0 then facts := facts.modify s (· ||| needs[r]!)
  for j in [0:rows.size] do
    for s in states[j]! do facts := facts.modify s (· ||| rows[j]!.2)
  -- Go back along the transitions until nothing is new.
  let mut todo := (Array.range g.ns).reverse
  let mut waiting : Array Bool := .replicate g.ns true
  while !todo.isEmpty do
    let t := todo.back!
    todo := todo.pop
    waiting := waiting.set! t false
    -- Its new transitions on nonterminals.
    let mut new := (facts[t]! &&& mask) ^^^ (followed[t]! &&& mask)
    followed := followed.set! t (facts[t]! &&& mask)
    let mut own := facts[t]!
    while new ≠ 0 do
      let A := Nat.log2 new
      new := new ^^^ 2 ^ A
      if A ≠ 0 then
        let u := g.goto t A
        gotos := gotos.push (t, A, u)
        fromStates := fromStates.modify u (·.push t)
        let f := facts[u]! ||| g.entered (g.nt + A)
        if f ≠ facts[u]! then
          facts := facts.set! u f
          unless waiting[u]! do
            waiting := waiting.set! u true
            todo := todo.push u
        own := own ||| (f >>> w)
    if own ≠ facts[t]! then
      facts := facts.set! t own
      unless waiting[t]! do
        waiting := waiting.set! t true
        todo := todo.push t
    -- What it needs below, for each state that leads to it.
    let up := facts[t]! >>> w
    for j in fromRows[t]! do
      let (b, f) := rows[j]!
      if f ||| up ≠ f then
        rows := rows.set! j (b, f ||| up)
        for s in states[j]! do
          if facts[s]! ||| up ≠ facts[s]! then
            facts := facts.modify s (· ||| up)
            unless waiting[s]! do
              waiting := waiting.set! s true
              todo := todo.push s
    for s in fromStates[t]! do
      if facts[s]! ||| up ≠ facts[s]! then
        facts := facts.modify s (· ||| up)
        unless waiting[s]! do
          waiting := waiting.set! s true
          todo := todo.push s
  return ⟨facts, rows, gotos⟩

/-- The potential: `Cert.Data.weights`, `bound`, `R` and `M`. -/
structure Potential where
  weights : Array Nat
  bound : Array Nat
  R : Nat
  M : Nat

def potential (g : Input) (gotos : Array (Nat × Nat × Nat)) : Except String Potential := do
  let rules := g.rules.toList.drop 2
  -- The symbols that derive the empty string.
  let mut empty : Array Bool := .replicate (g.nt + g.nn) false
  let mut changed := true
  while changed do
    changed := false
    for (lhs, rhs) in rules do
      if !empty[lhs]! ∧ rhs.all (empty[·]!) then
        empty := empty.set! lhs true
        changed := true
  -- Their factors: more for the first symbol of a rule than for the rule's own.
  let mut weights : Array Nat := .replicate (g.nt + g.nn) 0
  let mut rounds := 0
  changed := true
  while changed do
    changed := false
    rounds := rounds + 1
    if rounds > 100 then throw "a cycle of rules that derive the empty string"
    for (lhs, rhs) in rules do
      if let X :: _ := rhs then
        if rhs.all (empty[·]!) ∧ weights[X]! ≤ weights[lhs]! then
          weights := weights.set! X (weights[lhs]! + 1)
          changed := true
  let R := weights.foldl max 0 + 1
  -- The numbers of the states.
  let light := gotos.filter fun (_, A, _) => empty[g.nt + A]!
  let mut bound : Array Nat := .replicate g.ns 0
  rounds := 0
  changed := true
  while changed do
    changed := false
    rounds := rounds + 1
    if rounds > 200 then throw "a cycle of states that reduce by empty rules"
    for (s, _, t) in light do
      if bound[s]! ≤ R * bound[t]! then
        bound := bound.set! s (R * bound[t]! + 1)
        changed := true
  let M := R * bound.foldl max 0 + 1
  -- The weights of the others: less for the left-hand side of a rule with one such symbol than
  -- for that symbol.
  let mut rank : Array Nat := .replicate (g.nt + g.nn) 0
  rounds := 0
  changed := true
  while changed do
    changed := false
    rounds := rounds + 1
    if rounds > 200 then throw "a cycle of rules with one symbol"
    for (lhs, rhs) in rules do
      if let [X] := rhs.filter (!empty[·]!) then
        if !empty[lhs]! ∧ rank[lhs]! ≤ rank[X]! then
          rank := rank.set! lhs (rank[X]! + 1)
          changed := true
  let top := rank.foldl max 0
  for X in [0:g.nt + g.nn] do
    unless empty[X]! do weights := weights.set! X ((2 * (top + 2) - rank[X]!) * M)
  return ⟨weights, bound, R, M⟩

/-! ### Definitions -/

/-- A balanced tree over the values `xs[lo..hi]`, whose index is their key. -/
partial def treeExpr (α : Expr) (keys : Array Nat) (xs : Array Expr) (lo hi : Nat) : Expr :=
  if hi ≤ lo + 1 then mkApp2 (.const ``Tree.leaf []) α xs[lo]!
  else
    let mid := (lo + hi) / 2
    mkApp4 (.const ``Tree.node []) α (mkRawNatLit keys[mid]!) (treeExpr α keys xs lo mid)
      (treeExpr α keys xs mid hi)

def tree (α : Expr) (xs : Array Expr) : Expr := treeExpr α (.range xs.size) xs 0 xs.size

/-- `bison_certificate "tables.rs" "symbols.rs" "gram.y"`: see the top of this file. The paths
are relative to the Lean file. -/
syntax (name := certificate) "bison_certificate " str str str : command

@[command_elab certificate] def elabCertificate : CommandElab := fun stx => do
  let get {α : Type} : Except String α → CommandElabM α
    | .ok x => pure x
    | .error e => throwErrorAt stx e
  let file ← get (Read.file (← IO.FS.readFile (← Read.path stx[1])))
  -- Bison's other name of symbol 0 is `"end of file"`.
  let names := (← get (symbolNames (← IO.FS.readFile (← Read.path stx[2])))).set! 0 "$end"
  let grammar ← get (Read.grammar (← IO.FS.readFile (← Read.path stx[3])))
  let array (n : String) := ((file.arrays.find? (·.name = n)).map (·.entries)).getD #[]
  let number (n : String) := ((file.numbers.find? (·.1 = n)).map (·.2.2)).getD 0
  let numbers : Std.HashMap String Nat := .ofList names.toList.zipIdx
  let some start := grammar[0]? | throwErrorAt stx "no rules"
  let mut rules : Array (Nat × List Nat) := #[]
  for (lhs, rhs) in #[("", []), ("$accept", [start.1, "$end"])] ++ grammar do
    rules := rules.push (numbers.getD lhs 0, rhs.map (numbers.getD · 0))
  let g : Input := {
    nt := (number "YYNTOKENS").toNat, nn := (number "YYNNTS").toNat
    ns := (number "YYNSTATES").toNat, nr := (number "YYNRULES").toNat
    last := (number "YYLAST").toNat, final := (number "YYFINAL").toNat
    pactNinf := number "YYPACT_NINF", tableNinf := number "YYTABLE_NINF"
    yypact := array "YYPACT", yydefact := array "YYDEFACT", yypgoto := array "YYPGOTO"
    yydefgoto := array "YYDEFGOTO", yytable := array "YYTABLE", yycheck := array "YYCHECK"
    names, rules }
  unless rules.size = g.nr + 1 do throwErrorAt stx "not the rules that the tables are of"
  let f := facts g
  let p ← get (potential g f.gotos)
  let nat := .const ``Nat []
  let lit := mkRawNatLit
  let raw (x : Int) (bias : Nat) : Nat := (x + (bias : Int)).toNat
  let entries := (Array.range ((g.last + 64) / 64)).map fun j =>
    let part (t : Array Int) := (Array.range 64).map fun i => (t[64 * j + i]?.map (raw · 32768)).getD 0
    lit (pack 16 (part g.yycheck ++ part g.yytable))
  let rows := f.rows.qsort fun a b => a.1 < b.1
  let pair := mkApp2 (.const ``Prod [.zero, .zero]) nat nat
  let rowTree := treeExpr pair (rows.map fun r => raw r.1 (2 ^ 31))
    (rows.map fun r => mkApp4 (.const ``Prod.mk [.zero, .zero]) nat nat (lit (raw r.1 (2 ^ 31))) (lit r.2))
    0 rows.size
  let needs := (Array.range (g.nr + 1)).map fun r => lit (if r = 0 then 0 else g.needsOf r)
  let mut gotosOf : Array (Array Nat) := .replicate g.ns #[]
  for (s, A, _) in f.gotos do gotosOf := gotosOf.modify s (·.push A)
  let ns ← getCurrNamespace
  let define (name : Name) (type value : Expr) (doc : String) := liftCoreM do
    addDecl (.defnDecl { name := ns ++ name, levelParams := [], type, value, hints := .abbrev, safety := .safe })
    modifyEnv (addNoncomputable · (ns ++ name))
    addDocStringCore (ns ++ name) doc
  let natList := .app (.const ``List [.zero]) nat
  let ruleType := mkApp2 (.const ``Prod [.zero, .zero]) nat natList
  let treeOf (α : Expr) := Expr.app (.const ``Tree []) α
  let tables : List (Name × Expr × Expr × String) := [
    (`entries, treeOf nat, tree nat entries, "`Cert.Data.entries`"),
    (`facts, treeOf nat, tree nat (f.facts.map lit), "`Cert.Data.facts`"),
    (`gotos, treeOf nat, tree nat (gotosOf.map (lit <| pack 10 ·)), "`Cert.Data.gotos`"),
    (`rows, treeOf pair, rowTree, "`Cert.Data.rows`"),
    (`needs, treeOf nat, tree nat needs, "`Cert.Data.needs`"),
    (`rules, treeOf ruleType, tree ruleType (rules.map fun (lhs, rhs) =>
      mkApp4 (.const ``Prod.mk [.zero, .zero]) nat natList (lit lhs)
        (Read.listExpr nat (rhs.reverse.map lit))), "`Cert.Data.rules`"),
    (`weights, nat, lit (pack 32 p.weights), "`Cert.Data.weights`"),
    (`bound, nat, lit (pack 32 p.bound), "`Cert.Data.bound`"),
    (`names, treeOf (.const ``String []), tree (.const ``String []) (names.map mkStrLit),
      "The names of the symbols, in Bison's numbers.")]
  for (name, type, value, doc) in tables do define name type value doc
  let packed (n : String) (bias : Nat) := lit (pack 16 ((array n).map (raw · bias)))
  let fields := [lit g.nt, lit g.nn, lit g.ns, lit g.nr, lit g.last, lit g.final,
    lit (raw g.pactNinf (2 ^ 31)), lit (raw g.tableNinf 32768),
    packed "YYPGOTO" 32768, packed "YYDEFGOTO" 0] ++
    [`entries, `facts, `gotos, `rows, `needs, `rules, `weights, `bound].map
      (fun n => mkConst (ns ++ n)) ++
    [lit p.R, lit p.M]
  define `data (.const ``Data []) (mkAppN (.const ``Data.mk []) fields.toArray)
    "The certificate for the tables of the grammar."

end Cert.Compute
